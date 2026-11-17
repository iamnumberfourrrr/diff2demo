//! A small fine-grained reactive runtime (signals, effects, scopes), single-threaded like the browser.
//!
//! Why hand-rolled: it replaces React's `useState`/`useEffect`/`useSyncExternalStore` in about 300 lines, so the
//! shipped wasm stays small (see SIZE.md). The model is Solid's: reading a [`Signal`] inside an [`effect`]
//! subscribes that effect; writing re-runs the subscribers. Effects own what they create (nested effects, event
//! listeners, cleanups), so re-running or disposing an effect tears the old DOM subtree's reactivity down.
//!
//! Rules a porter must know:
//! * Signals are cheap `Clone` handles (an `Rc`); clone into closures (`let s = s.clone();`).
//! * Effects run synchronously when a signal is set, unless inside [`batch`] (then once, at the end).
//! * Never hold a `with()` borrow while calling `set()` on the same signal.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// Subscribers of one signal: the effects that read it last time they ran.
type Subs = RefCell<Vec<Id>>;

/// A slot in the runtime's arena; `generation` makes a stale id (of a disposed, recycled slot) harmless.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Id {
    idx: usize,
    generation: u32,
}

#[derive(Default)]
struct Node {
    generation: u32,
    alive: bool,
    queued: bool,
    f: Option<Rc<RefCell<dyn FnMut()>>>,
    deps: Vec<Rc<Subs>>,
    cleanups: Vec<Box<dyn FnOnce()>>,
    children: Vec<Id>,
}

#[derive(Default)]
struct Runtime {
    nodes: Vec<Node>,
    free: Vec<usize>,
    /// The effect whose reads are being tracked.
    observer: Option<Id>,
    /// Who owns things created now (children, cleanups). Differs from `observer` only inside [`untrack`].
    owner: Option<Id>,
    queue: VecDeque<Id>,
    batch: u32,
    flushing: bool,
}

thread_local! {
    static RT: RefCell<Runtime> = RefCell::new(Runtime::default());
}

fn with_rt<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RT.with(|rt| f(&mut rt.borrow_mut()))
}

impl Runtime {
    fn node(&mut self, id: Id) -> Option<&mut Node> {
        self.nodes.get_mut(id.idx).filter(|n| n.alive && n.generation == id.generation)
    }
}

fn new_node(f: Option<Rc<RefCell<dyn FnMut()>>>) -> Id {
    with_rt(|rt| {
        let idx = rt.free.pop().unwrap_or_else(|| {
            rt.nodes.push(Node::default());
            rt.nodes.len() - 1
        });
        let generation = rt.nodes[idx].generation;
        rt.nodes[idx] = Node { generation, alive: true, f, ..Node::default() };
        let id = Id { idx, generation };
        if let Some(p) = rt.owner.and_then(|o| rt.node(o)) {
            p.children.push(id);
        }
        id
    })
}

/// Tear down what a node owns (children, cleanups, subscriptions) but keep the node.
fn cleanup(id: Id) {
    let (children, cleanups, deps) = with_rt(|rt| match rt.node(id) {
        Some(n) => (std::mem::take(&mut n.children), std::mem::take(&mut n.cleanups), std::mem::take(&mut n.deps)),
        None => Default::default(),
    });
    for child in children.into_iter().rev() {
        dispose(child);
    }
    for c in cleanups.into_iter().rev() {
        c();
    }
    for subs in deps {
        subs.borrow_mut().retain(|s| *s != id);
    }
}

fn dispose(id: Id) {
    cleanup(id);
    with_rt(|rt| {
        if let Some(n) = rt.node(id) {
            n.alive = false;
            n.f = None;
            n.generation = n.generation.wrapping_add(1);
            rt.free.push(id.idx);
        }
    });
}

fn run(id: Id) {
    let Some(f) = with_rt(|rt| rt.node(id).and_then(|n| n.f.clone())) else { return };
    cleanup(id);
    let prev = with_rt(|rt| (rt.observer.replace(id), rt.owner.replace(id)));
    (f.borrow_mut())();
    with_rt(|rt| {
        rt.observer = prev.0;
        rt.owner = prev.1;
    });
}

fn schedule(id: Id) {
    with_rt(|rt| {
        if let Some(n) = rt.node(id) {
            if !n.queued {
                n.queued = true;
                rt.queue.push_back(id);
            }
        }
    });
}

fn flush() {
    if with_rt(|rt| std::mem::replace(&mut rt.flushing, true)) {
        return;
    }
    while let Some(id) = with_rt(|rt| rt.queue.pop_front()) {
        let live = with_rt(|rt| match rt.node(id) {
            Some(n) => {
                n.queued = false;
                true
            }
            None => false,
        });
        if live {
            run(id);
        }
    }
    with_rt(|rt| rt.flushing = false);
}

fn notify(subs: &Subs) {
    let ids = subs.borrow().clone();
    for id in ids {
        schedule(id);
    }
    if with_rt(|rt| rt.batch == 0) {
        flush();
    }
}

fn track(subs: &Rc<Subs>) {
    with_rt(|rt| {
        let Some(obs) = rt.observer else { return };
        let Some(n) = rt.node(obs) else { return };
        let mut s = subs.borrow_mut();
        if !s.contains(&obs) {
            s.push(obs);
            n.deps.push(subs.clone());
        }
    });
}

/// A reactive value. Cloning shares it.
pub struct Signal<T> {
    value: Rc<RefCell<T>>,
    subs: Rc<Subs>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Signal { value: self.value.clone(), subs: self.subs.clone() }
    }
}

impl<T: 'static> Signal<T> {
    pub fn new(value: T) -> Self {
        Signal { value: Rc::new(RefCell::new(value)), subs: Rc::default() }
    }

    /// Borrow the value and subscribe the running effect.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        track(&self.subs);
        f(&self.value.borrow())
    }

    /// Borrow without subscribing (event handlers, one-off reads).
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.value.borrow())
    }

    /// Replace the value and re-run subscribers, even when equal; see [`Signal::set_if_changed`].
    pub fn set(&self, value: T) {
        *self.value.borrow_mut() = value;
        notify(&self.subs);
    }

    /// Mutate in place, then notify (for `Vec`/`HashMap` signals).
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        f(&mut self.value.borrow_mut());
        notify(&self.subs);
    }
}

impl<T: Clone + 'static> Signal<T> {
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    pub fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}

impl<T: PartialEq + 'static> Signal<T> {
    /// Set, notifying only when the value differs (what React's bail-out on equal state does).
    pub fn set_if_changed(&self, value: T) {
        if *self.value.borrow() != value {
            self.set(value);
        }
    }
}

/// Run `f` now and again whenever a signal it read changes. Owned by the current scope/effect.
pub fn effect(f: impl FnMut() + 'static) {
    let id = new_node(Some(Rc::new(RefCell::new(f))));
    batch(|| run(id));
}

/// A value derived from signals; recomputed when they change, notifying only when the result differs.
pub fn memo<T: PartialEq + 'static>(mut f: impl FnMut() -> T + 'static) -> Signal<T> {
    let cell: Rc<RefCell<Option<Signal<T>>>> = Rc::default();
    let c = cell.clone();
    effect(move || {
        let v = f();
        let existing = c.borrow().clone();
        match existing {
            Some(s) => s.set_if_changed(v),
            None => *c.borrow_mut() = Some(Signal::new(v)),
        }
    });
    let out = cell.borrow().clone();
    // Invariant: the effect above ran synchronously and filled the cell.
    out.unwrap_or_else(|| unreachable!("memo effect runs once on creation"))
}

/// Run `f` at disposal of the current owner (an effect re-run, a [`Scope`], an `each` row).
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    with_rt(|rt| {
        if let Some(n) = rt.owner.and_then(|o| rt.node(o)) {
            n.cleanups.push(Box::new(f));
        } else {
            // No owner (created outside any scope): it lives for the page, so there is nothing to clean up.
            std::mem::forget(f);
        }
    });
}

/// Group updates: effects run once when the outermost batch ends.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    with_rt(|rt| rt.batch += 1);
    let r = f();
    let flush_now = with_rt(|rt| {
        rt.batch -= 1;
        rt.batch == 0
    });
    if flush_now {
        flush();
    }
    r
}

/// Read signals inside `f` without subscribing the running effect to them.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let prev = with_rt(|rt| rt.observer.take());
    let r = f();
    with_rt(|rt| rt.observer = prev);
    r
}

/// An ownership root: everything created inside `build` is disposed by [`Scope::dispose`] (or with the parent
/// scope/effect it was created under).
pub struct Scope(Id);

impl Scope {
    /// Create a scope under the current owner and run `build` in it.
    pub fn new<R>(build: impl FnOnce() -> R) -> (Scope, R) {
        let id = new_node(None);
        let prev = with_rt(|rt| (rt.observer.take(), rt.owner.replace(id)));
        let r = build();
        with_rt(|rt| {
            rt.observer = prev.0;
            rt.owner = prev.1;
        });
        (Scope(id), r)
    }

    pub fn dispose(self) {
        dispose(self.0);
    }

    /// Dispose what the last build created under this scope, then run `build` under it again. The scope itself
    /// stays alive, so an effect can rebuild its rows without owning them (see `dom::region`).
    pub fn rebuild<R>(&self, build: impl FnOnce() -> R) -> R {
        cleanup(self.0);
        let prev = with_rt(|rt| (rt.observer.take(), rt.owner.replace(self.0)));
        let r = build();
        with_rt(|rt| {
            rt.observer = prev.0;
            rt.owner = prev.1;
        });
        r
    }
}

/// Run `build` in a new top-level scope not owned by anything (the app root). Never disposed.
pub fn root<R>(build: impl FnOnce() -> R) -> R {
    let prev = with_rt(|rt| (rt.observer.take(), rt.owner.take()));
    let (_scope, r) = Scope::new(build);
    with_rt(|rt| {
        rt.observer = prev.0;
        rt.owner = prev.1;
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
        (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)))
    }

    #[test]
    fn effect_reruns_on_set() {
        let s = Signal::new(1);
        let seen = Rc::new(RefCell::new(vec![]));
        let (s2, seen2) = (s.clone(), seen.clone());
        effect(move || seen2.borrow_mut().push(s2.get()));
        s.set(2);
        s.set(3);
        assert_eq!(*seen.borrow(), vec![1, 2, 3]);
    }

    #[test]
    fn untracked_read_does_not_subscribe() {
        let s = Signal::new(1);
        let (runs, _) = counter();
        let (s2, r2) = (s.clone(), runs.clone());
        effect(move || {
            r2.set(r2.get() + 1);
            s2.get_untracked();
            untrack(|| s2.get());
        });
        s.set(2);
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn dependencies_are_dynamic() {
        let (flag, a, b) = (Signal::new(true), Signal::new(0), Signal::new(0));
        let (runs, _) = counter();
        let (f2, a2, b2, r2) = (flag.clone(), a.clone(), b.clone(), runs.clone());
        effect(move || {
            r2.set(r2.get() + 1);
            if f2.get() { a2.get() } else { b2.get() };
        });
        b.set(1); // not read yet
        assert_eq!(runs.get(), 1);
        flag.set(false);
        assert_eq!(runs.get(), 2);
        a.set(1); // no longer read
        assert_eq!(runs.get(), 2);
        b.set(2);
        assert_eq!(runs.get(), 3);
    }

    #[test]
    fn batch_runs_effects_once() {
        let (a, b) = (Signal::new(0), Signal::new(0));
        let (runs, _) = counter();
        let (a2, b2, r2) = (a.clone(), b.clone(), runs.clone());
        effect(move || {
            r2.set(r2.get() + 1);
            a2.get();
            b2.get();
        });
        batch(|| {
            a.set(1);
            b.set(1);
        });
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn memo_notifies_only_on_change() {
        let s = Signal::new(3);
        let s2 = s.clone();
        let parity = memo(move || s2.get() % 2);
        let (runs, _) = counter();
        let (p2, r2) = (parity.clone(), runs.clone());
        effect(move || {
            r2.set(r2.get() + 1);
            p2.get();
        });
        s.set(5); // same parity
        assert_eq!(runs.get(), 1);
        s.set(6);
        assert_eq!(runs.get(), 2);
        assert_eq!(parity.get(), 0);
    }

    #[test]
    fn rerun_disposes_children_and_runs_cleanups() {
        let outer = Signal::new(0);
        let inner = Signal::new(0);
        let (child_runs, cleanups) = counter();
        let (o2, i2, c2, k2) = (outer.clone(), inner.clone(), child_runs.clone(), cleanups.clone());
        effect(move || {
            o2.get();
            let (i3, c3) = (i2.clone(), c2.clone());
            effect(move || {
                i3.get();
                c3.set(c3.get() + 1);
            });
            let k3 = k2.clone();
            on_cleanup(move || k3.set(k3.get() + 1));
        });
        assert_eq!((child_runs.get(), cleanups.get()), (1, 0));
        inner.set(1);
        assert_eq!(child_runs.get(), 2);
        outer.set(1); // old child disposed, new one created
        assert_eq!((child_runs.get(), cleanups.get()), (3, 1));
        inner.set(2); // only the new child reacts
        assert_eq!(child_runs.get(), 4);
    }

    #[test]
    fn scope_dispose_stops_effects() {
        let s = Signal::new(0);
        let (runs, cleanups) = counter();
        let (s2, r2, k2) = (s.clone(), runs.clone(), cleanups.clone());
        let (scope, ()) = Scope::new(move || {
            effect(move || {
                s2.get();
                r2.set(r2.get() + 1);
            });
            on_cleanup(move || k2.set(k2.get() + 1));
        });
        s.set(1);
        assert_eq!(runs.get(), 2);
        scope.dispose();
        s.set(2);
        assert_eq!((runs.get(), cleanups.get()), (2, 1));
    }

    #[test]
    fn effect_writing_its_own_dependency_settles() {
        let s = Signal::new(0);
        let s2 = s.clone();
        effect(move || {
            if s2.get() < 3 {
                s2.set(s2.get() + 1);
            }
        });
        assert_eq!(s.get(), 3);
    }

    #[test]
    fn rows_survive_equal_key_rerun_and_die_with_their_owner() {
        // Mirrors `dom::region`: the effect re-runs on every key notify, and the rows live under a scope made
        // outside that effect, so the re-run must not dispose them.
        let key = Signal::new(1);
        let sig = Signal::new(0);
        let (runs, torn) = counter();
        let (outer, ()) = Scope::new(|| {
            let rows = Scope::new(|| ()).0;
            let (k2, s2, r2, t2) = (key.clone(), sig.clone(), runs.clone(), torn.clone());
            let last = Cell::new(None);
            effect(move || {
                let k = k2.get();
                if last.get() == Some(k) {
                    return;
                }
                last.set(Some(k));
                rows.rebuild(|| {
                    let (s3, r3) = (s2.clone(), r2.clone());
                    effect(move || {
                        r3.set(r3.get() + 1);
                        s3.get();
                    });
                    let t3 = t2.clone();
                    on_cleanup(move || t3.set(t3.get() + 1));
                });
            });
        });
        assert_eq!(runs.get(), 1);
        key.set(1); // equal key: the effect re-runs but keeps the rows
        sig.set(1);
        assert_eq!(runs.get(), 2, "rows survive an equal-key re-run");
        assert_eq!(torn.get(), 0);
        key.set(2); // new key: rows rebuilt
        assert_eq!(torn.get(), 1);
        assert_eq!(runs.get(), 3);
        outer.dispose();
        assert_eq!(torn.get(), 2, "outer teardown disposes the rows");
        sig.set(2);
        assert_eq!(runs.get(), 3, "disposed rows no longer react");
    }

    #[test]
    fn update_mutates_in_place() {
        let v = Signal::new(vec![1]);
        let seen = Rc::new(Cell::new(0));
        let (v2, s2) = (v.clone(), seen.clone());
        effect(move || s2.set(v2.with(|v| v.len())));
        v.update(|v| v.push(2));
        assert_eq!(seen.get(), 2);
    }
}
