//! Minimal US-layout virtual keyboard used for integration tests.

use std::{
    io::{Seek, SeekFrom, Write},
    os::fd::AsFd,
};

use miuni_protocol::virtual_keyboard_v1::{
    zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_registry, wl_seat},
};
use xkbcommon::xkb;

struct State {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(7), qh, ()));
                }
                "zwp_virtual_keyboard_manager_v1" if state.manager.is_none() => {
                    state.manager = Some(registry.bind(name, 1, qh, ()));
                }
                _ => {}
            }
        }
    }
}

wayland_client::delegate_noop!(State: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);
wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);

/// Return the evdev keycode. `zwp_virtual_keyboard_v1.key` carries evdev
/// keycodes; the compositor adds the 8-key XKB offset itself.
fn keycode(ch: char) -> Option<u32> {
    let evdev = match ch.to_ascii_lowercase() {
        'q' => 16,
        'w' => 17,
        'e' => 18,
        'r' => 19,
        't' => 20,
        'y' => 21,
        'u' => 22,
        'i' => 23,
        'o' => 24,
        'p' => 25,
        'a' => 30,
        's' => 31,
        'd' => 32,
        'f' => 33,
        'g' => 34,
        'h' => 35,
        'j' => 36,
        'k' => 37,
        'l' => 38,
        'z' => 44,
        'x' => 45,
        'c' => 46,
        'v' => 47,
        'b' => 48,
        'n' => 49,
        'm' => 50,
        ' ' => 57,
        '\n' => 28,
        '\x7f' => 14,
        '\t' => 15,
        '\x1b' => 1,
        _ => return None,
    };
    Some(evdev)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = std::env::args().nth(1).unwrap_or_else(|| "hel \n".into());
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = State {
        seat: None,
        manager: None,
    };
    queue.roundtrip(&mut state)?;

    let seat = state.seat.clone().ok_or("no wl_seat")?;
    let manager = state.manager.clone().ok_or("no virtual keyboard manager")?;
    let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());

    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &context,
        "",
        "pc105",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or("build US keymap")?;
    let mut keymap_text = keymap
        .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
        .into_bytes();
    keymap_text.push(0);
    let mut file = tempfile::tempfile()?;
    file.write_all(&keymap_text)?;
    file.seek(SeekFrom::Start(0))?;
    keyboard.keymap(
        xkb::KEYMAP_FORMAT_TEXT_V1,
        file.as_fd(),
        keymap_text.len() as u32,
    );
    queue.roundtrip(&mut state)?;

    for ch in text.chars() {
        let Some(key) = keycode(ch) else {
            continue;
        };
        let shifted = ch.is_ascii_uppercase();
        if shifted {
            keyboard.key(0, 42, 1);
        }
        keyboard.key(0, key, 1);
        keyboard.key(0, key, 0);
        if shifted {
            keyboard.key(0, 42, 0);
        }
        queue.roundtrip(&mut state)?;
    }

    keyboard.destroy();
    queue.roundtrip(&mut state)?;
    Ok(())
}
