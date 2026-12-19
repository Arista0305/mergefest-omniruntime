//! The smallest OmniRuntime app: it logs one line.

/// omnirt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    omnirt_guest::log("Hello from OmniRuntime!");
}
