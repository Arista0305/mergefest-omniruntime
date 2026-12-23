wit_bindgen::generate!({ path: "../../wit", world: "guest" });

struct Hello;

impl Guest for Hello {
    fn run() {
        omnirt::app::logging::log("Hello from a component!");
    }
}

export!(Hello);
