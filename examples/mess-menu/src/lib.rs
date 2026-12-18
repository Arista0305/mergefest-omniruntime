//! Greets the person using it by name, then shows today's mess menu.
//!
//! Shows a data point: the name comes from the person openrt runs the app as, and only
//! if `app.toml` asks for `person.full_name` and the host grants it. In Omniport, the
//! person would be whoever opened the app.

use openrt_guest::{log, person};

/// openrt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    // `None` means the run has no person, e.g. `openrt run --grant person.full_name`
    // without `--person` or `--as`.
    match person::full_name() {
        Some(name) => log(&format!("Hello, {name}!")),
        None => log("Hello! (openrt didn't say who you are)"),
    }
    log("Today's menu: poha for breakfast, rajma chawal for lunch, paneer and roti for dinner.");
}
