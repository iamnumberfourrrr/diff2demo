//! The screen as `uiautomator dump` describes it: a tree of `<node>` elements with their class, text,
//! resource-id, content-desc and bounds. Parsed by hand: the format is small and fixed, and a general XML parser
//! would cost binary size for nothing.

use d2d_types::plan::Rect;
use d2d_types::{Result, err};

/// One view on screen. `bounds` are device pixels.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Node {
    pub class: String,
    pub text: String,
    pub resource_id: String,
    pub content_desc: String,
    pub package: String,
    pub bounds: Rect,
    pub clickable: bool,
    pub enabled: bool,
    pub checked: bool,
    pub focused: bool,
    pub scrollable: bool,
    pub password: bool,
    /// Index of the parent in [`Hierarchy::nodes`]; `None` for the root.
    pub parent: Option<usize>,
    pub depth: usize,
}

impl Node {
    /// The last part of the class name: `Button` for `android.widget.Button`.
    pub fn short_class(&self) -> &str {
        self.class.rsplit('.').next().unwrap_or(&self.class)
    }

    /// The ARIA-like role selectors use, so `role=button[name="Save"]` reads the same on every Platform.
    pub fn role(&self) -> &'static str {
        match self.short_class() {
            "Button" | "MaterialButton" | "AppCompatButton" | "ImageButton" | "AppCompatImageButton"
            | "FloatingActionButton" | "ExtendedFloatingActionButton" | "ToggleButton" | "Chip" => "button",
            "EditText" | "AppCompatEditText" | "TextInputEditText" | "AutoCompleteTextView"
            | "MultiAutoCompleteTextView" => "textbox",
            "CheckBox" | "AppCompatCheckBox" | "MaterialCheckBox" | "CheckedTextView" => "checkbox",
            "Switch" | "SwitchCompat" | "SwitchMaterial" | "MaterialSwitch" => "switch",
            "RadioButton" | "AppCompatRadioButton" | "MaterialRadioButton" => "radio",
            "SeekBar" | "AppCompatSeekBar" | "Slider" | "RatingBar" => "slider",
            "ProgressBar" => "progressbar",
            "Spinner" | "AppCompatSpinner" => "combobox",
            "ImageView" | "AppCompatImageView" | "ShapeableImageView" => {
                if self.clickable { "button" } else { "img" }
            }
            "TextView" | "AppCompatTextView" | "MaterialTextView" => {
                if self.clickable { "button" } else { "text" }
            }
            "RecyclerView" | "ListView" | "GridView" => "list",
            "WebView" => "document",
            // Compose and custom views report a plain View: what it does is what it is.
            _ if self.clickable => "button",
            _ => "generic",
        }
    }

    /// The accessible name: content-desc, else text.
    pub fn name(&self) -> &str {
        if self.content_desc.is_empty() { &self.text } else { &self.content_desc }
    }

    /// The resource-id without its package prefix: `save` for `com.example:id/save`.
    pub fn short_id(&self) -> &str {
        match self.resource_id.split_once(":id/") {
            Some((_, id)) => id,
            None => &self.resource_id,
        }
    }

    /// Has an area on screen. Off-screen and zero-sized views are not targets.
    pub fn visible_in(&self, screen: (f64, f64)) -> bool {
        let b = self.bounds;
        b.width > 0.0 && b.height > 0.0 && b.x < screen.0 && b.y < screen.1 && b.x + b.width > 0.0 && b.y + b.height > 0.0
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.bounds.x + self.bounds.width / 2.0, self.bounds.y + self.bounds.height / 2.0)
    }
}

/// Every node of one dump, in document order (a parent before its children).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Hierarchy {
    pub nodes: Vec<Node>,
}

impl Hierarchy {
    /// Parses `uiautomator dump` output. Text around the XML (adb's "UI hierchary dumped to" line) is ignored.
    pub fn parse(xml: &str) -> Result<Hierarchy> {
        let start = xml.find("<hierarchy").ok_or_else(|| err!("uiautomator gave no hierarchy: {}", first_line(xml)))?;
        let mut nodes: Vec<Node> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut rest = &xml[start..];
        while let Some(lt) = rest.find('<') {
            rest = &rest[lt..];
            if rest.starts_with("</node") {
                stack.pop();
                rest = after(rest, '>');
                continue;
            }
            if !rest.starts_with("<node") {
                rest = after(rest, '>');
                continue;
            }
            let end = tag_end(rest).ok_or_else(|| err!("uiautomator dump is cut short"))?;
            let tag = &rest[5..end];
            let self_closing = tag.trim_end().ends_with('/');
            let mut n = Node { parent: stack.last().copied(), depth: stack.len(), ..Node::default() };
            for (k, v) in attributes(tag) {
                match k {
                    "class" => n.class = v,
                    "text" => n.text = v,
                    "resource-id" => n.resource_id = v,
                    "content-desc" => n.content_desc = v,
                    "package" => n.package = v,
                    "bounds" => n.bounds = parse_bounds(&v).unwrap_or_default(),
                    "clickable" => n.clickable = v == "true",
                    "enabled" => n.enabled = v == "true",
                    "checked" => n.checked = v == "true",
                    "focused" => n.focused = v == "true",
                    "scrollable" => n.scrollable = v == "true",
                    "password" => n.password = v == "true",
                    _ => {}
                }
            }
            nodes.push(n);
            if !self_closing {
                stack.push(nodes.len() - 1);
            }
            rest = &rest[end + 1..];
        }
        Ok(Hierarchy { nodes })
    }

    /// True when `node` is `ancestor` or lies inside it.
    pub fn is_within(&self, node: usize, ancestor: usize) -> bool {
        let mut at = Some(node);
        while let Some(i) = at {
            if i == ancestor {
                return true;
            }
            at = self.nodes.get(i).and_then(|n| n.parent);
        }
        false
    }

    /// The nearest node at or above `i` that takes taps: where a tap on a label really lands.
    pub fn clickable_ancestor(&self, i: usize) -> usize {
        let mut at = Some(i);
        while let Some(j) = at {
            if self.nodes[j].clickable {
                return j;
            }
            at = self.nodes[j].parent;
        }
        i
    }

    /// The node holding input focus, if any.
    pub fn focused(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.focused)
    }

    /// A short text outline for a Repair: one line per named or interactive node.
    pub fn outline(&self, screen: (f64, f64), max_lines: usize) -> String {
        let mut out = Vec::new();
        for n in &self.nodes {
            if !n.visible_in(screen) {
                continue;
            }
            let role = n.role();
            let named = !n.name().is_empty() || !n.resource_id.is_empty();
            if !named && role == "generic" {
                continue;
            }
            let mut line = format!("{}{role}", "  ".repeat(n.depth.min(8)));
            if !n.name().is_empty() {
                line.push_str(&format!(" \"{}\"", n.name()));
            }
            if !n.resource_id.is_empty() {
                line.push_str(&format!(" id={}", n.short_id()));
            }
            out.push(line);
            if out.len() >= max_lines {
                out.push("…".into());
                break;
            }
        }
        out.join("\n")
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or_default()
}

fn after(s: &str, c: char) -> &str {
    match s.find(c) {
        Some(i) => &s[i + 1..],
        None => "",
    }
}

/// Index of the `>` closing the tag at the start of `s`, skipping `>` inside quoted values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// `name="value"` pairs of a tag body, values unescaped.
fn attributes(tag: &str) -> Vec<(&str, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().trim_start_matches('/').trim();
        let after_eq = rest[eq + 1..].trim_start();
        let Some(q) = after_eq.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let body = &after_eq[1..];
        let Some(close) = body.find(q) else { break };
        out.push((name.rsplit(char::is_whitespace).next().unwrap_or(name), unescape(&body[..close])));
        rest = &body[close + 1..];
    }
    out
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';') else { break };
        let ent = &rest[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `[left,top][right,bottom]` as a rectangle.
pub fn parse_bounds(s: &str) -> Option<Rect> {
    let nums: Vec<f64> = s
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [l, t, r, b] = nums[..] else { return None };
    Some(Rect { x: l, y: t, width: r - l, height: b - t })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.example.shop" content-desc="" clickable="false" enabled="true" focused="false" scrollable="false" password="false" bounds="[0,0][1080,2400]"><node index="0" text="Cart &amp; checkout" resource-id="com.example.shop:id/title" class="android.widget.TextView" package="com.example.shop" content-desc="" clickable="false" enabled="true" bounds="[48,160][1032,260]" /><node index="1" text="" resource-id="com.example.shop:id/pay" class="android.widget.LinearLayout" package="com.example.shop" content-desc="" clickable="true" enabled="true" bounds="[48,2100][1032,2260]"><node index="0" text="Pay now" resource-id="" class="android.widget.TextView" package="com.example.shop" content-desc="" clickable="false" enabled="true" bounds="[400,2140][680,2220]" /></node></node></hierarchy>
UI hierchary dumped to: /dev/tty"#;

    #[test]
    fn parses_nodes_parents_and_entities() {
        let h = Hierarchy::parse(XML).unwrap();
        assert_eq!(h.nodes.len(), 4);
        assert_eq!(h.nodes[1].text, "Cart & checkout");
        assert_eq!(h.nodes[1].short_id(), "title");
        assert_eq!(h.nodes[3].parent, Some(2));
        assert_eq!(h.nodes[3].depth, 2);
        assert_eq!(h.nodes[2].bounds, Rect { x: 48.0, y: 2100.0, width: 984.0, height: 160.0 });
        assert_eq!(h.clickable_ancestor(3), 2);
        assert!(h.is_within(3, 0) && !h.is_within(1, 2));
    }

    #[test]
    fn roles_follow_the_class_and_clickability() {
        let h = Hierarchy::parse(XML).unwrap();
        assert_eq!(h.nodes[1].role(), "text");
        assert_eq!(h.nodes[2].role(), "button");
        let n = Node { class: "android.widget.EditText".into(), ..Node::default() };
        assert_eq!(n.role(), "textbox");
    }

    #[test]
    fn a_dump_without_a_hierarchy_is_an_error() {
        assert!(Hierarchy::parse("ERROR: could not get idle state.").is_err());
    }

    #[test]
    fn outline_lists_named_nodes() {
        let h = Hierarchy::parse(XML).unwrap();
        let o = h.outline((1080.0, 2400.0), 20);
        assert!(o.contains("text \"Cart & checkout\" id=title"), "{o}");
        assert!(o.contains("button id=pay"), "{o}");
    }
}
