    use std::cell::RefCell;

    std::thread_local! {
        static HEARD: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    }

    fn hear(line: &str) {
        HEARD.with(|h| {
            if let Some(heard) = h.borrow_mut().as_mut() {
                heard.push(line.to_string());
            }
        });
    }

    /// Hear what this thread files from now on.
    pub fn listen() {
        makepad_script::inspect_registry::set_error_hook(hear);
        HEARD.with(|h| {
            h.borrow_mut().get_or_insert_with(Vec::new);
        });
    }

    /// What this thread filed since it listened or last asked.
    pub fn take() -> Vec<String> {
        HEARD.with(|h| h.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
    }
