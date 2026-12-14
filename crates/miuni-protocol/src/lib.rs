//! Direct Wayland protocol bindings used by Miuni.
//!
//! The XML specifications are vendored from wlroots. They are protocol
//! definitions, not an input method framework or runtime dependency.

pub mod input_method_v2 {
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3;

    pub mod __interfaces {
        use wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/input-method-unstable-v2.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../protocols/input-method-unstable-v2.xml");
}

pub mod virtual_keyboard_v1 {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/virtual-keyboard-unstable-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../protocols/virtual-keyboard-unstable-v1.xml");
}
