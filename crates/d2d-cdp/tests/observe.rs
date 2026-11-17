//! `observe` prints a field's value the way Playwright's ariaSnapshot does: `textbox "Search": eggs`.
//! Skips with a note when no Chrome is found.

mod common;

use d2d_cdp::browser::{SessionOptions, open_session};
use d2d_cdp::locate::observe;
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};

const PAGE: &str = r#"<!doctype html><html><body>
<label for="q">Search tasks</label><input id="q" type="text">
<label for="n">Notes</label><textarea id="n">default text</textarea>
<label for="s">Size</label><select id="s"><option>One</option><option selected>Two</option></select>
<label for="p">Password</label><input id="p" type="password" value="secret">
</body></html>"#;

#[test]
fn observe_prints_text_field_values_and_selected_option_but_not_passwords() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else { return };
    let port = common::serve(vec![("/", "text/html", PAGE.to_string())]);
    let opts = SessionOptions { viewport: Viewport { width: 800, height: 600 }, chrome: Some(chrome), ..Default::default() };
    let cfg = BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None };
    let s = open_session(&cfg, opts).expect("launch Chrome");
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");
    // The value a `fill` leaves behind, set the way the engine's fill does: through the element's value property.
    s.page.evaluate("document.querySelector('#q').value = 'eggs'").expect("fill");

    let tree = observe(&s.page, None);
    let lines: Vec<&str> = tree.lines().map(str::trim).collect();
    assert!(lines.contains(&r#"- textbox "Search tasks": eggs"#), "text input value missing:\n{tree}");
    assert!(lines.contains(&r#"- textbox "Notes": default text"#), "textarea value missing:\n{tree}");
    assert!(lines.contains(&r#"- combobox "Size": Two"#), "selected option missing:\n{tree}");
    assert!(lines.iter().any(|l| l.starts_with(r#"- textbox "Password""#)), "password field missing:\n{tree}");
    assert!(!tree.contains("secret"), "password value leaked:\n{tree}");
    // A textarea's default text and a select's options are its value, not outline nodes.
    assert!(!tree.contains("- text: default text") && !tree.contains("- option"), "field children printed:\n{tree}");
}
