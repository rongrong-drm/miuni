use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    os::fd::AsFd,
};

use miuni_protocol::{
    input_method_v2::{
        zwp_input_method_keyboard_grab_v2, zwp_input_method_manager_v2, zwp_input_method_v2,
    },
    virtual_keyboard_v1::{zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum,
    protocol::{wl_registry, wl_seat},
};

struct State {
    seat: Option<wl_seat::WlSeat>,
    input_method_manager: Option<zwp_input_method_manager_v2::ZwpInputMethodManagerV2>,
    virtual_keyboard_manager: Option<zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1>,
    input_method: Option<zwp_input_method_v2::ZwpInputMethodV2>,
    keyboard_grab: Option<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2>,
    virtual_keyboard: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1>,
    keymap: Option<(u32, Vec<u8>)>,
    serial: u32,
    active: bool,
    once: bool,
    list_only: bool,
    quit: bool,
}

impl State {
    fn new(once: bool, list_only: bool) -> Self {
        Self {
            seat: None,
            input_method_manager: None,
            virtual_keyboard_manager: None,
            input_method: None,
            keyboard_grab: None,
            virtual_keyboard: None,
            keymap: None,
            serial: 0,
            active: false,
            once,
            list_only,
            quit: false,
        }
    }

    fn initialize(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        let seat = self.seat.clone().ok_or("wl_seat is not advertised")?;
        let im_manager = self
            .input_method_manager
            .clone()
            .ok_or("zwp_input_method_manager_v2 is not advertised")?;
        let vk_manager = self
            .virtual_keyboard_manager
            .clone()
            .ok_or("zwp_virtual_keyboard_manager_v1 is not advertised")?;

        self.virtual_keyboard = Some(vk_manager.create_virtual_keyboard(&seat, qh, ()));
        self.input_method = Some(im_manager.get_input_method(&seat, qh, ()));
        Ok(())
    }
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
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                println!("global {name}: {interface} v{version}");
                match interface.as_str() {
                    "wl_seat" if state.seat.is_none() => {
                        let bound_version = version.min(7);
                        state.seat = Some(registry.bind(name, bound_version, qh, ()));
                    }
                    "zwp_input_method_manager_v2" if state.input_method_manager.is_none() => {
                        state.input_method_manager = Some(registry.bind(name, 1, qh, ()));
                    }
                    "zwp_virtual_keyboard_manager_v1"
                        if state.virtual_keyboard_manager.is_none() =>
                    {
                        state.virtual_keyboard_manager = Some(registry.bind(name, 1, qh, ()));
                    }
                    _ => {}
                }
            }
            wl_registry::Event::GlobalRemove { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities {
                capabilities: WEnum::Value(capabilities),
            } => {
                println!(
                    "seat capabilities: keyboard={} pointer={} touch={}",
                    capabilities.contains(wl_seat::Capability::Keyboard),
                    capabilities.contains(wl_seat::Capability::Pointer),
                    capabilities.contains(wl_seat::Capability::Touch),
                );
            }
            wl_seat::Event::Name { name } => println!("seat name: {name}"),
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_v2::ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        input_method: &zwp_input_method_v2::ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_v2::Event::Activate => {
                state.active = true;
                println!("input method activated");
                if state.keyboard_grab.is_none() {
                    state.keyboard_grab = Some(input_method.grab_keyboard(qh, ()));
                    println!("keyboard grab requested");
                }
            }
            zwp_input_method_v2::Event::Deactivate => {
                state.active = false;
                println!("input method deactivated");
                if let Some(grab) = state.keyboard_grab.take() {
                    grab.release();
                    println!("keyboard grab released");
                }
            }
            zwp_input_method_v2::Event::SurroundingText {
                text,
                cursor,
                anchor,
            } => {
                println!("surrounding text: {text:?}, cursor={cursor}, anchor={anchor}");
            }
            zwp_input_method_v2::Event::TextChangeCause { cause } => {
                println!("text change cause: {cause:?}");
            }
            zwp_input_method_v2::Event::ContentType { hint, purpose } => {
                println!("content type: hint={hint:?}, purpose={purpose:?}");
            }
            zwp_input_method_v2::Event::Done => {
                state.serial += 1;
                println!("done, serial={}", state.serial);
                if state.once
                    && state.active
                    && state.keyboard_grab.is_some()
                    && state.keymap.is_some()
                {
                    state.quit = true;
                }
            }
            zwp_input_method_v2::Event::Unavailable => {
                println!("input method unavailable (another input method may own this seat)");
                state.quit = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_keyboard_grab_v2::Event::Keymap { format, fd, size } => {
                let mut file = File::from(fd);
                file.seek(SeekFrom::Start(0)).expect("seek keymap fd");
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).expect("read keymap fd");
                println!(
                    "keyboard keymap: format={format:?}, size={size}, read={}",
                    bytes.len()
                );

                if let Some(virtual_keyboard) = &state.virtual_keyboard {
                    let mut temp = tempfile::tempfile().expect("create keymap tempfile");
                    temp.write_all(&bytes).expect("write keymap tempfile");
                    temp.seek(SeekFrom::Start(0)).expect("seek keymap tempfile");
                    virtual_keyboard.keymap(format.into(), temp.as_fd(), size);
                    state.keymap = Some((format.into(), bytes));
                    println!("keymap forwarded to virtual keyboard");
                }
            }
            zwp_input_method_keyboard_grab_v2::Event::Key {
                serial,
                time,
                key,
                state: key_state,
            } => {
                println!("key: serial={serial}, time={time}, key={key}, state={key_state:?}");
                if let Some(virtual_keyboard) = &state.virtual_keyboard {
                    virtual_keyboard.key(time, key, key_state.into());
                }
            }
            zwp_input_method_keyboard_grab_v2::Event::Modifiers {
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => {
                println!(
                    "modifiers: serial={serial}, depressed={mods_depressed}, latched={mods_latched}, locked={mods_locked}, group={group}"
                );
                if let Some(virtual_keyboard) = &state.virtual_keyboard {
                    virtual_keyboard.modifiers(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            zwp_input_method_keyboard_grab_v2::Event::RepeatInfo { rate, delay } => {
                println!("keyboard repeat: rate={rate}, delay={delay}");
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);
wayland_client::delegate_noop!(State: ignore zwp_input_method_manager_v2::ZwpInputMethodManagerV2);
wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut once = false;
    let mut list_only = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--once" => once = true,
            "--list" => list_only = true,
            "--help" | "-h" => {
                println!("usage: miuni-probe [--list] [--once]");
                println!("  --list   list Wayland globals and exit");
                println!("  --once   exit after the first active input-method frame");
                return Ok(());
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let conn = Connection::connect_to_env()?;
    let mut event_queue = conn.new_event_queue();
    let qh = event_queue.handle();
    let display = conn.display();
    let _registry = display.get_registry(&qh, ());

    let mut state = State::new(once, list_only);
    event_queue.roundtrip(&mut state)?;

    if state.list_only {
        return Ok(());
    }

    state.initialize(&qh)?;
    println!("Miuni protocol probe ready. Focus a text field and type.");
    println!("Press Ctrl+C to exit.");

    while !state.quit {
        event_queue.blocking_dispatch(&mut state)?;
    }

    println!("probe finished");
    Ok(())
}
