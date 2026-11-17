//! Port of `packages/studio/src/components/ActionList.tsx`: a Step's Actions as sentences, each with Pick, move and
//! remove tools and an Advanced panel of technical fields, plus the Add Action menu.
//!
//! Rows are rebuilt only when the count changes; moving or editing an Action updates its row in place, so focus stays
//! put. The menu follows the keyboard rules ADR 0010 asks the port to carry itself (arrows move focus, Escape returns
//! it to the trigger), as `git_controls` does.

use std::cell::Cell;
use std::rc::Rc;

use d2d_types::plan::Action;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent, Node};

use crate::components::action_fields::{action_fields, shown, Row};
use crate::components::fields::select_field;
use crate::components::marks::fail_x;
use crate::dom::{document, E};
use crate::rt::Signal;
use crate::support::plan::{
    change_kind, default_action, describe_action, kind_of, move_in, remove_at, replace_at, ActionKind, RetargetField,
    ACTION_KINDS,
};
use crate::support::popover::Popover;
use crate::ui::icon_data::Icon;
use crate::ui::icons::icon;

/// Actions that need no element. Element Actions come from Pick or Teach, not from this menu.
const ADDABLE: [(ActionKind, &str); 6] = [
    (ActionKind::Wait, "Wait"),
    (ActionKind::WaitUntil, "Wait until…"),
    (ActionKind::Press, "Press a key"),
    (ActionKind::Goto, "Go to an address"),
    (ActionKind::Scroll, "Scroll the page"),
    (ActionKind::Click, "An element Action, by selector"),
];

/// The menu's position under its trigger; hidden by appending `display: none`.
const MENU_STYLE: &str = "position: absolute; top: calc(100% + 4px); left: 0; z-index: 30";

/// What every row reads and writes. `shown` is the row count already on screen: rows past it are `added`
/// (they animate in). It is lowered when the list shrinks and never raised.
struct Ctx {
    actions: Signal<Vec<Action>>,
    locked: Signal<bool>,
    selected: Signal<Option<usize>>,
    failed: Signal<Option<usize>>,
    on_select: Rc<dyn Fn(usize)>,
    on_change: Rc<dyn Fn(Vec<Action>)>,
    on_pick: Rc<dyn Fn(usize, RetargetField)>,
    shown: Cell<usize>,
}

/// The Step's Actions. `selected` and `failed` are row indices; `on_select(j)` runs when row `j` takes focus;
/// `on_change` receives the whole next list; `on_pick(j, field)` asks the Live Page for an element.
pub fn action_list(
    actions: Signal<Vec<Action>>,
    locked: Signal<bool>,
    selected: Signal<Option<usize>>,
    failed: Signal<Option<usize>>,
    on_select: Rc<dyn Fn(usize)>,
    on_change: Rc<dyn Fn(Vec<Action>)>,
    on_pick: Rc<dyn Fn(usize, RetargetField)>,
) -> E {
    let initial = actions.with_untracked(|v| v.len());
    let ctx = Rc::new(Ctx {
        actions,
        locked,
        selected,
        failed,
        on_select,
        on_change,
        on_pick,
        shown: Cell::new(initial),
    });
    let count = ctx.clone();
    let rows = ctx.clone();
    let list = E::new("ol").class("action-list").attr("aria-label", "Actions").region(
        move || count.actions.with(|v| v.len()),
        move |n: &usize| {
            let n = *n;
            if n < rows.shown.get() {
                rows.shown.set(n);
            }
            let from = rows.shown.get();
            (0..n).map(|j| action_row(&rows, j, j >= from)).collect()
        },
    );
    let empty = ctx.clone();
    E::new("div")
        .class("actions")
        .child(E::new("h4").class("actions-title").text("Actions"))
        .child(shown(
            E::new("p")
                .class("muted")
                .text("No Actions yet. Turn on Teach and do it once on the Live Page, or Pick an element."),
            move || empty.actions.with(|v| v.is_empty()),
        ))
        .child(list)
        .child(add_menu(&ctx))
}

/// Row `j`, reading its Action from the list each time it is needed. `added` marks a row that was not on screen before.
fn action_row(ctx: &Rc<Ctx>, j: usize, added: bool) -> E {
    let row = row_for(ctx, j);
    let selected = ctx.selected.clone();
    let select = ctx.on_select.clone();
    E::new("li")
        .bind_class(move || {
            let mut class = String::from("action");
            if selected.get() == Some(j) {
                class.push_str(" selected");
            }
            if added {
                class.push_str(" added");
            }
            class
        })
        .on("focusin", move |_| select(j))
        .child(header(ctx, &row, j))
        .child(advanced(&row))
}

/// The Row for list index `j`: each accessor reads the list at that index, so a move leaves rows in place.
fn row_for(ctx: &Rc<Ctx>, j: usize) -> Row {
    let (read, write, pick) = (ctx.clone(), ctx.clone(), ctx.clone());
    Row {
        get: Rc::new(move || read.actions.with(|v| v.get(j).cloned())),
        put: Rc::new(move |a: Action| {
            let next = write.actions.with_untracked(|v| replace_at(v, j, a));
            (write.on_change)(next);
        }),
        pick: Rc::new(move |field: RetargetField| (pick.on_pick)(j, field)),
        locked: ctx.locked.clone(),
    }
}

fn header(ctx: &Rc<Ctx>, row: &Row, j: usize) -> E {
    let words = row.get.clone();
    let failed = ctx.failed.clone();
    E::new("header")
        .class("action-head")
        .child(E::new("span").class("action-num").text(&(j + 1).to_string()))
        .child(
            E::new("span")
                .class("action-words")
                .text_with(move || words().map(|a| describe_action(&a)).unwrap_or_default()),
        )
        .child(shown(
            E::new("span").class("action-failed").child(fail_x()).text(" Failed here"),
            move || failed.get() == Some(j),
        ))
        .child(tools(ctx, row, j))
}

/// One icon button of a row: a `.icon-btn` with an aria-label, disabled while `disabled` holds.
fn tool(label: String, glyph: Icon, disabled: impl Fn() -> bool + 'static, press: impl FnMut() + 'static) -> E {
    E::new("button")
        .class("icon-btn")
        .attr("type", "button")
        .attr("aria-label", &label)
        .bind_flag("disabled", disabled)
        .on_click(press)
        .child(icon(glyph, 16))
}

fn tools(ctx: &Rc<Ctx>, row: &Row, j: usize) -> E {
    let has_selector = row.get.clone();
    let pick_row = row.clone();
    let pick = shown(
        tool(
            format!("Pick the element of Action {} on the Live Page", j + 1),
            Icon::Crosshair,
            {
                let locked = ctx.locked.clone();
                move || locked.get()
            },
            move || (pick_row.pick)(RetargetField::Selector),
        )
        .attr("title", "Pick on page"),
        move || has_selector().is_some_and(|a| a.selector().is_some()),
    );

    let (up_ctx, up_locked) = (ctx.clone(), ctx.locked.clone());
    let up = tool(
        format!("Move Action {} up", j + 1),
        Icon::ArrowUp,
        move || up_locked.get() || j == 0,
        move || {
            let next = up_ctx.actions.with_untracked(|v| move_in(v, j, -1));
            (up_ctx.on_change)(next);
        },
    );

    let (down_ctx, down_locked, down_list) = (ctx.clone(), ctx.locked.clone(), ctx.actions.clone());
    let down = tool(
        format!("Move Action {} down", j + 1),
        Icon::ArrowDown,
        move || down_locked.get() || down_list.with(|v| j + 1 >= v.len()),
        move || {
            let next = down_ctx.actions.with_untracked(|v| move_in(v, j, 1));
            (down_ctx.on_change)(next);
        },
    );

    let (rm_ctx, rm_locked) = (ctx.clone(), ctx.locked.clone());
    let remove = tool(
        format!("Remove Action {}", j + 1),
        Icon::Trash2,
        move || rm_locked.get(),
        move || {
            let next = rm_ctx.actions.with_untracked(|v| remove_at(v, j));
            (rm_ctx.on_change)(next);
        },
    );

    E::new("span").class("action-tools").child(pick).child(up).child(down).child(remove)
}

/// The technical fields of one Action, behind an "Advanced" disclosure. The panel is kept in the DOM and toggled with
/// `hidden`, which the stylesheet honours for `.advanced-body`.
fn advanced(row: &Row) -> E {
    let open = Signal::new(false);
    let (expanded, toggle, hidden) = (open.clone(), open.clone(), open.clone());
    let trigger = E::new("button")
        .class("link-btn")
        .attr("type", "button")
        .bind_attr_with("aria-expanded", move || Some(expanded.get().to_string()))
        .on_click(move || toggle.set(!toggle.get()))
        .text("Advanced");
    let body = E::new("div")
        .class("advanced-body")
        .bind_attr_with("hidden", move || (!hidden.get()).then(String::new))
        .child(kind_select(row));
    E::new("div")
        .class("advanced")
        .child(trigger)
        .child(action_fields(body, row.clone()))
}

/// The Kind select: switching kind keeps the Action's fields that still apply (`change_kind`).
fn kind_select(row: &Row) -> E {
    let get = row.get.clone();
    let write = row.clone();
    let options: Vec<(&str, &str)> = ACTION_KINDS.iter().map(|k| (k.name(), k.label())).collect();
    select_field(
        "Kind",
        move || get().map_or_else(String::new, |a| kind_of(&a).name().to_string()),
        &options,
        row.locked.clone(),
        move |name: String| {
            let Some(kind) = ACTION_KINDS.into_iter().find(|k| k.name() == name) else { return };
            if let Some(a) = (write.get)() {
                (write.put)(change_kind(&a, kind));
            }
        },
    )
}

/// The Add Action menu: a trigger and a menu that renders at its foot. Outside presses and Escape close it.
fn add_menu(ctx: &Rc<Ctx>) -> E {
    let pop = Popover::new();
    let menu_items: Vec<E> = ADDABLE.iter().map(|&(kind, label)| menu_item(ctx, &pop, kind, label)).collect();
    let open = pop.clone();
    let menu = E::new("div")
        .class("menu")
        .attr("role", "menu")
        .attr("tabindex", "-1")
        .bind_attr_with("style", move || {
            Some(if open.is_open() { MENU_STYLE.to_string() } else { format!("{MENU_STYLE}; display: none") })
        })
        .children(menu_items);
    let menu_el: Element = menu.el().clone();

    let trigger = E::new("button")
        .class("btn small")
        .attr("type", "button")
        .attr("aria-haspopup", "menu")
        .bind_attr_with("aria-expanded", {
            let p = pop.clone();
            move || Some(p.is_open().to_string())
        })
        .bind_flag("disabled", {
            let locked = ctx.locked.clone();
            move || locked.get()
        })
        .child(icon(Icon::Plus, 16))
        .text(" Add Action");
    let trigger_el: Element = trigger.el().clone();
    let trigger = trigger.on_click({
        let (p, menu_el) = (pop.clone(), menu_el.clone());
        move || {
            p.set_open(!p.is_open());
            if p.is_open() {
                if let Some(first) = items(&menu_el).first() {
                    let _ = first.focus();
                }
            }
        }
    });

    let menu = menu.on("keydown", {
        let (p, menu_el) = (pop.clone(), menu_el.clone());
        move |ev: Event| key_nav(&ev, &menu_el, &trigger_el, &p)
    });
    let wrapper = E::new("div")
        .attr("style", "position: relative; justify-self: start")
        .child(trigger)
        .child(menu);
    pop.set_root(wrapper.el().as_ref());
    wrapper
}

fn menu_item(ctx: &Rc<Ctx>, pop: &Popover, kind: ActionKind, label: &str) -> E {
    let (actions, on_change, p) = (ctx.actions.clone(), ctx.on_change.clone(), pop.clone());
    E::new("button")
        .class("menu-item")
        .attr("type", "button")
        .attr("role", "menuitem")
        .on_click(move || {
            let next = actions.with_untracked(|v| {
                let mut next = v.clone();
                next.push(default_action(kind, ""));
                next
            });
            p.set_open(false);
            on_change(next);
        })
        .text(label)
}

/// Arrow keys move focus through the menu's items; Escape closes it and returns focus to the trigger.
pub fn key_nav(ev: &Event, menu: &Element, trigger: &Element, pop: &Popover) {
    let Some(key) = ev.dyn_ref::<KeyboardEvent>().map(|k| k.key()) else { return };
    let step = match key.as_str() {
        "ArrowDown" => 1,
        "ArrowUp" => -1,
        "Escape" => {
            ev.prevent_default();
            pop.set_open(false);
            if let Some(button) = trigger.dyn_ref::<HtmlElement>() {
                let _ = button.focus();
            }
            return;
        }
        _ => return,
    };
    ev.prevent_default();
    step_focus(menu, step);
}

/// The menu's items, in DOM order.
pub fn items(menu: &Element) -> Vec<HtmlElement> {
    let Ok(list) = menu.query_selector_all(".menu-item") else { return Vec::new() };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<HtmlElement>().ok())
        .collect()
}

/// Moves focus `step` items from the focused one (wrapping); from outside the menu, Down starts at the first item.
pub fn step_focus(menu: &Element, step: i32) {
    let items = items(menu);
    let Some(len) = i32::try_from(items.len()).ok().filter(|n| *n > 0) else { return };
    let active = document().and_then(|d| d.active_element());
    let current = active.and_then(|a| {
        let node: &Node = a.as_ref();
        items.iter().position(|i| i.is_same_node(Some(node)))
    });
    let next = match current {
        Some(i) => (i as i32 + step).rem_euclid(len),
        None if step > 0 => 0,
        None => len - 1,
    };
    let _ = items[next as usize].focus();
}
