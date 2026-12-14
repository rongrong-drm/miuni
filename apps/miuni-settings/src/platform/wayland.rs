//! Wayland session probe.
//!
//! Opens a short-lived second Wayland connection and lists globals. This is
//! the only place that talks to the compositor outside of GDK, and it runs on a
//! worker thread. No X11, no XWayland fallback.

use std::collections::HashSet;

use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle};

use miuni_settings_core::diagnostics::ProtocolSupport;

#[derive(Default)]
struct RegistryState {
    globals: HashSet<String>,
}

impl Dispatch<WlRegistry, ()> for RegistryState {
    fn event(
        state: &mut Self,
        _proxy: &WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { interface, .. } = event {
            state.globals.insert(interface);
        }
    }
}

/// Ask the compositor which input-method related globals it advertises.
///
/// Runs a full roundtrip, so it must not be called on the GTK main thread.
pub fn probe_protocols() -> ProtocolSupport {
    match probe_inner() {
        Ok(globals) => ProtocolSupport {
            input_method_v2: globals.contains("zwp_input_method_manager_v2"),
            text_input_v3: globals.contains("zwp_text_input_manager_v3"),
            virtual_keyboard_v1: globals.contains("zwp_virtual_keyboard_manager_v1"),
            layer_shell: globals.contains("zwlr_layer_shell_v1"),
            error: None,
        },
        Err(error) => ProtocolSupport {
            error: Some(error),
            ..ProtocolSupport::default()
        },
    }
}

fn probe_inner() -> Result<HashSet<String>, String> {
    let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let display = connection.display();
    let mut queue = connection.new_event_queue::<RegistryState>();
    let handle = queue.handle();
    let _registry = display.get_registry(&handle, ());
    let mut state = RegistryState::default();
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;
    Ok(state.globals)
}
