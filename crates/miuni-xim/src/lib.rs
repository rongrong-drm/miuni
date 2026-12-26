//! Minimal, event-driven XIM (X Input Method) server for XWayland clients.
//!
//! Miuni speaks `zwp_input_method_v2` + `zwp_text_input_v3` for native
//! Wayland applications.  X11 applications running under XWayland never see
//! those protocols; the portable, toolkit-independent bridge for them is the
//! XIM protocol over the XWayland X11 socket.  This crate implements the
//! server side of that protocol directly on top of the pure-Rust `x11rb`
//! connection:
//!
//! * no libX11 / libxcb linkage, so musl static builds and the settings GUI's
//!   zero-X11 dependency check stay intact;
//! * no worker threads and no polling timers for XWayland itself: the daemon
//!   folds the X11 socket into its existing `poll()` alongside the Wayland
//!   socket;
//! * the candidate window is created lazily only when a XIM client actually
//!   composes text, and is updated with a single `PutImage`.
//!
//! The crate intentionally contains only the X11 transport + protocol state
//! machine and the candidate window.  Input decoding, dictionaries and
//! candidate rendering remain in the daemon and `miuni-ui`.

mod popup;

use std::collections::VecDeque;
use std::fmt;

use x11rb::connection::Connection;
use x11rb::errors::{ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, CLIENT_MESSAGE_EVENT, ChangeWindowAttributesAux, ClientMessageEvent,
    ConnectionExt, CreateWindowAux, EventMask, PropMode, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};
pub use xim_parser::InputStyle;
use xim_parser::{
    Attr, CommitData, Feedback, ForwardEventFlag, InputStyleList, Point as XimPoint,
    PreeditDrawStatus, Request, XEvent, XimWrite,
};

pub use popup::{PopupEvent, pixels_to_x11};

/// Locale list advertised through the XIM LOCALES selection.  A server that
/// accepts every locale lets Xlib pick whatever `LANG`/`LC_CTYPE` the client
/// uses instead of falling back to its local nothing-input method.
const ALL_LOCALES: &str = include_str!("all_locales.txt");

/// Maximum bytes in a direct (format 8) XIM ClientMessage.
const XIM_CM_DATA_SIZE: usize = 20;
/// Forward both KeyPress and KeyRelease.  Releases are needed for Shift-tap
/// slot switching and for swallowing the matching key-up of a consumed key.
const FORWARD_KEY_EVENTS: u32 = 1 | 2;

/// Errors from the XWayland/XIM bridge.
#[derive(Debug)]
pub enum XimError {
    Connection(ConnectionError),
    Reply(ReplyError),
    ReplyOrId(ReplyOrIdError),
    Connect(String),
    Protocol(String),
    NameInUse(String),
}

impl fmt::Display for XimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connection(error) => write!(f, "X11 connection: {error}"),
            Self::Reply(error) => write!(f, "X11 reply: {error}"),
            Self::ReplyOrId(error) => write!(f, "X11 request: {error}"),
            Self::Connect(error) => write!(f, "cannot connect to X server: {error}"),
            Self::Protocol(error) => write!(f, "XIM protocol: {error}"),
            Self::NameInUse(name) => {
                write!(
                    f,
                    "XIM server @server={name} is already owned by another process"
                )
            }
        }
    }
}

impl std::error::Error for XimError {}

impl From<ConnectionError> for XimError {
    fn from(error: ConnectionError) -> Self {
        Self::Connection(error)
    }
}

impl From<ReplyError> for XimError {
    fn from(error: ReplyError) -> Self {
        Self::Reply(error)
    }
}

impl From<ReplyOrIdError> for XimError {
    fn from(error: ReplyOrIdError) -> Self {
        Self::ReplyOrId(error)
    }
}

impl From<xim_parser::ReadError> for XimError {
    fn from(error: xim_parser::ReadError) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// A focusable XIM input context, returned to the daemon on `FocusIn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XimFocus {
    /// Internal per-connection id; also used as the XIM input-method id.
    pub client_id: u16,
    pub ic_id: u16,
    /// Input style selected by the client (Preedit*/Status* bits).
    pub input_style: InputStyle,
    pub client_window: u32,
    pub focus_window: u32,
}

/// A key event forwarded by an XIM client.
#[derive(Clone, Copy, Debug)]
pub struct XimKeyEvent {
    pub focus: XimFocus,
    /// X11 core event type (2 = KeyPress, 3 = KeyRelease).
    pub response_type: u8,
    /// X11 keycode, equal to evdev + 8 (same as an XKB keycode).
    pub detail: u8,
    pub sequence: u16,
    pub time: u32,
    pub root: u32,
    pub event: u32,
    pub child: u32,
    pub root_x: i16,
    pub root_y: i16,
    pub event_x: i16,
    pub event_y: i16,
    pub state: u16,
    pub same_screen: bool,
    /// Serial number from the client's ForwardEvent; echoed on pass-through.
    pub serial_number: u16,
    /// Client asked for a synchronous reply (we answer after processing).
    pub synchronous: bool,
}

impl XimKeyEvent {
    fn to_xevent(self) -> XEvent {
        XEvent {
            response_type: self.response_type,
            detail: self.detail,
            sequence: self.sequence,
            time: self.time,
            root: self.root,
            event: self.event,
            child: self.child,
            root_x: self.root_x,
            root_y: self.root_y,
            event_x: self.event_x,
            event_y: self.event_y,
            state: self.state,
            same_screen: self.same_screen,
        }
    }
}

/// Root coordinates describing where the candidate window should appear.
#[derive(Clone, Copy, Debug, Default)]
pub struct XimAnchor {
    /// Caret spot reported through `XNSpotLocation`, translated to root.
    pub spot: Option<(i32, i32)>,
    /// Root position and size of the focused window (fallback anchor).
    pub window_rect: Option<(i32, i32, u16, u16)>,
}

/// Events emitted to the daemon.  The backend can also emit popup pointer
/// events; see [`PopupEvent`].
#[derive(Debug)]
pub enum BackendEvent {
    FocusIn(XimFocus),
    FocusOut(XimFocus),
    Reset(XimFocus),
    /// The focused client reported a text caret anchor (spot/area), which
    /// means a real editable field gained focus.  Daemons can use this to
    /// enable composition without treating every focused XIM window as text
    /// input.
    TextInput(XimFocus),
    Popup(PopupEvent),
    SelectionLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FocusRef {
    client_id: u16,
    ic_id: u16,
}

struct InputContext {
    id: u16,
    style: InputStyle,
    has_style: bool,
    client_window: Window,
    focus_window: Window,
    spot: Option<XimPoint>,
    area: Option<xim_parser::Rectangle>,
    /// Cached root origin + size of the focus/client window used for anchors.
    /// Cleared when the window attributes or focus change so steady typing
    /// needs no X11 roundtrips to place the candidate popup.
    window_geometry: Option<(Window, i32, i32, u16, u16)>,
    preedit_started: bool,
    prev_preedit_chars: usize,
    last_preedit: String,
}

impl InputContext {
    fn new(id: u16) -> Self {
        Self {
            id,
            style: InputStyle::empty(),
            has_style: false,
            client_window: NONE,
            focus_window: NONE,
            spot: None,
            area: None,
            window_geometry: None,
            preedit_started: false,
            prev_preedit_chars: 0,
            last_preedit: String::new(),
        }
    }

    fn reset_preedit_state(&mut self) {
        self.preedit_started = false;
        self.prev_preedit_chars = 0;
        self.last_preedit.clear();
    }
}

struct Client {
    /// Connection/input-method id assigned by the XIM server.
    id: u16,
    /// Window the application passed in `_XIM_XCONNECT`.
    window: Window,
    /// Per-client window used by the X server for XIM protocol messages.
    accept_window: Window,
    opened: bool,
    use_utf8: bool,
    ics: Vec<InputContext>,
    next_ic_id: u16,
}

impl Client {
    fn find_ic(&self, ic_id: u16) -> Option<&InputContext> {
        self.ics.iter().find(|ic| ic.id == ic_id)
    }

    fn find_ic_mut(&mut self, ic_id: u16) -> Option<&mut InputContext> {
        self.ics.iter_mut().find(|ic| ic.id == ic_id)
    }
}

#[derive(Clone, Copy)]
struct Atoms {
    xim_servers: Atom,
    locales: Atom,
    transport: Atom,
    protocol: Atom,
    xconnect: Atom,
    server: Atom,
    resource_manager: Atom,
}

/// Pure-Rust XIM server plus lazily created X11 candidate window.
pub struct XimBackend {
    conn: RustConnection,
    screen_num: usize,
    root: Window,
    server_window: Window,
    root_width: u16,
    root_height: u16,
    atoms: Atoms,
    /// Pool of pre-interned property atoms for messages larger than 20 bytes.
    /// Interning a fresh atom for every preedit/commit would add an X11
    /// roundtrip per key; rotating through this pool keeps replies write-only.
    data_atoms: Vec<Atom>,
    next_data_atom: usize,
    im_name: String,
    locales: String,
    clients: Vec<Client>,
    next_client_id: u16,
    focused: Option<FocusRef>,
    /// ForwardEvents received from clients but not yet handed to the daemon.
    /// Server->client `Commit`/`ForwardEvent` frames carry XIM's SYNCHRONOUS
    /// flag; we keep only one client key in flight until the client acks it.
    /// This prevents libX11's single "fabricated event" flag from being
    /// cleared while a second synthesized event is still queued (which would
    /// otherwise send that event back through XIM and can reorder commits).
    pending_keys: VecDeque<XimKeyEvent>,
    key_in_flight: Option<XimKeyEvent>,
    sync_pending: Option<FocusRef>,
    xft_scale: Option<f64>,
    verbose: bool,
    popup: popup::PopupState,
}

impl XimBackend {
    /// Connect to the X server selected by `display` (`None` uses `$DISPLAY`)
    /// and announce ourselves as the XIM server `@server=<im_name>`.
    pub fn connect(display: Option<&str>, im_name: &str, verbose: bool) -> Result<Self, XimError> {
        let (conn, screen_num) = RustConnection::connect(display)
            .map_err(|error| XimError::Connect(error.to_string()))?;
        let screen = conn.setup().roots[screen_num].clone();
        let root = screen.root;
        let root_width = screen.width_in_pixels;
        let root_height = screen.height_in_pixels;

        let server_atom_name = format!("@server={im_name}");
        let atoms = intern_atoms(
            &conn,
            &[
                "XIM_SERVERS",
                "LOCALES",
                "TRANSPORT",
                "_XIM_PROTOCOL",
                "_XIM_XCONNECT",
                &server_atom_name,
                "RESOURCE_MANAGER",
            ],
        )?;
        let atoms = Atoms {
            xim_servers: atoms[0],
            locales: atoms[1],
            transport: atoms[2],
            protocol: atoms[3],
            xconnect: atoms[4],
            server: atoms[5],
            resource_manager: atoms[6],
        };

        // Refuse to steal the selection from an already running input method
        // (for example fcitx5 or ibus when sharing XMODIFIERS).
        let owner = conn.get_selection_owner(atoms.server)?.reply()?.owner;
        if owner != NONE {
            return Err(XimError::NameInUse(im_name.to_owned()));
        }

        let server_window: Window = conn.generate_id()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            server_window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(EventMask::NO_EVENT),
        )?;

        // Rebuild the XIM_SERVERS list without a stale entry for our own name.
        let existing_reply = conn
            .get_property(false, root, atoms.xim_servers, AtomEnum::ATOM, 0, 1_000_000)?
            .reply()?;
        let mut servers: Vec<Atom> = existing_reply
            .value32()
            .map(|values| values.filter(|atom| *atom != atoms.server).collect())
            .unwrap_or_default();
        servers.insert(0, atoms.server);
        conn.set_selection_owner(server_window, atoms.server, CURRENT_TIME)?;
        let owner = conn.get_selection_owner(atoms.server)?.reply()?.owner;
        if owner != server_window {
            return Err(XimError::NameInUse(im_name.to_owned()));
        }
        conn.change_property32(
            PropMode::REPLACE,
            root,
            atoms.xim_servers,
            AtomEnum::ATOM,
            &servers,
        )?;

        // Watch RESOURCE_MANAGER (Xft.dpi) so the popup follows display scale
        // changes without polling.
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;

        // Pre-intern a rotating pool of property atoms in one roundtrip.
        let names: Vec<String> = (0..256)
            .map(|index| format!("_MIUNI_XIM_DATA_{index}"))
            .collect();
        let cookies = names
            .iter()
            .map(|name| conn.intern_atom(false, name.as_bytes()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut data_atoms = Vec::with_capacity(cookies.len());
        for cookie in cookies {
            data_atoms.push(cookie.reply()?.atom);
        }

        let mut backend = Self {
            conn,
            screen_num,
            root,
            server_window,
            root_width,
            root_height,
            atoms,
            data_atoms,
            next_data_atom: 0,
            im_name: im_name.to_owned(),
            locales: format!("@locale={ALL_LOCALES}"),
            clients: Vec::new(),
            next_client_id: 1,
            focused: None,
            pending_keys: VecDeque::new(),
            key_in_flight: None,
            sync_pending: None,
            xft_scale: None,
            verbose,
            popup: popup::PopupState::new(&screen),
        };
        backend.refresh_xft_scale();
        backend.conn.flush()?;
        Ok(backend)
    }

    /// Raw X11 socket fd for the daemon's `poll()` loop.
    pub fn fd(&self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd as _;
        self.conn.stream().as_raw_fd()
    }

    pub fn im_name(&self) -> &str {
        &self.im_name
    }

    pub fn screen_size(&self) -> (u16, u16) {
        (self.root_width, self.root_height)
    }

    /// Fractional XWayland scale derived from `Xft.dpi` when available.
    /// `xwayland-satellite` keeps `Xft.dpi` in sync with the output scale.
    pub fn scale_hint(&self) -> Option<f64> {
        self.xft_scale
    }

    pub fn flush(&self) -> Result<(), XimError> {
        self.conn.flush()?;
        Ok(())
    }

    /// Drain all currently pending X11 events without blocking.
    pub fn poll_events(&mut self) -> Result<Vec<BackendEvent>, XimError> {
        let mut out = Vec::new();
        loop {
            match self.conn.poll_for_event() {
                Ok(Some(event)) => {
                    if let Err(error) = self.handle_event(event, &mut out) {
                        if self.verbose {
                            eprintln!("xwayland: ignored X11 event error: {error}");
                        }
                    }
                }
                Ok(None) => break,
                Err(error) => return Err(error.into()),
            }
        }
        let _ = popup::flush_connection(&self.conn);
        Ok(out)
    }

    /// Return the next client key event that may be processed now.
    ///
    /// At most one key is in flight, and while the client owes us a
    /// synchronous acknowledgement for a previously forwarded event or commit
    /// no further keys are released. This keeps ordering intact for toolkits
    /// (notably libX11) without any polling or extra threads.
    pub fn next_key_event(&mut self) -> Option<XimKeyEvent> {
        if self.sync_pending.is_some() || self.key_in_flight.is_some() {
            return None;
        }
        while let Some(key) = self.pending_keys.pop_front() {
            if self.key_is_focused(&key) && self.find_ic_indices(key.focus).is_some() {
                self.key_in_flight = Some(key);
                return Some(key);
            }
        }
        None
    }

    fn key_is_focused(&self, key: &XimKeyEvent) -> bool {
        is_focused_ic(self.focused, key.focus.client_id, key.focus.ic_id)
    }

    /// Drop queued client keys and any pending synchronous acknowledgement.
    /// Called when another frontend (native Wayland) takes focus so stale
    /// XWayland key events can never leak into the new session.
    pub fn clear_pending_events(&mut self) {
        self.pending_keys.clear();
        self.key_in_flight = None;
        self.sync_pending = None;
    }

    fn refresh_xft_scale(&mut self) {
        let Ok(cookie) = self.conn.get_property(
            false,
            self.root,
            self.atoms.resource_manager,
            AtomEnum::STRING,
            0,
            1024,
        ) else {
            return;
        };
        let Ok(reply) = cookie.reply() else {
            return;
        };
        if let Some(scale) = parse_xft_dpi_scale(&reply.value) {
            self.xft_scale = Some(scale);
        }
    }

    fn handle_event(&mut self, event: Event, out: &mut Vec<BackendEvent>) -> Result<(), XimError> {
        if self.handle_popup_x11_event(&event, out) {
            return Ok(());
        }
        match event {
            Event::SelectionRequest(request) if request.owner == self.server_window => {
                self.handle_selection_request(request)?;
            }
            Event::SelectionClear(clear) if clear.selection == self.atoms.server => {
                out.push(BackendEvent::SelectionLost);
            }
            Event::ClientMessage(message) => {
                self.handle_client_message(message, out)?;
            }
            Event::DestroyNotify(destroy) => {
                if let Some(index) = self
                    .clients
                    .iter()
                    .position(|client| client.window == destroy.window)
                {
                    self.remove_client(index, out);
                }
            }
            Event::ConfigureNotify(configure) => {
                // The application window moved or resized: recompute the root
                // geometry lazily on the next anchor query instead of doing a
                // TranslateCoordinates roundtrip on every keystroke.
                for client in &mut self.clients {
                    if client.window == configure.window {
                        for ic in &mut client.ics {
                            ic.window_geometry = None;
                        }
                    }
                }
            }
            Event::PropertyNotify(property)
                if property.window == self.root && property.atom == self.atoms.resource_manager =>
            {
                self.refresh_xft_scale();
            }
            Event::Error(error) if self.verbose => {
                eprintln!("xwayland: X11 protocol error: {error:?}");
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_selection_request(
        &mut self,
        request: x11rb::protocol::xproto::SelectionRequestEvent,
    ) -> Result<(), XimError> {
        let data: Option<&[u8]> = if request.target == self.atoms.locales {
            Some(self.locales.as_bytes())
        } else if request.target == self.atoms.transport {
            Some(b"@transport=X/")
        } else {
            None
        };
        let property = if let Some(data) = data {
            let property = if request.property != NONE {
                request.property
            } else {
                request.target
            };
            self.conn.change_property8(
                PropMode::REPLACE,
                request.requestor,
                property,
                request.target,
                data,
            )?;
            property
        } else {
            NONE
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            property,
            time: request.time,
            target: request.target,
            selection: request.selection,
            requestor: request.requestor,
            sequence: 0,
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }

    fn handle_client_message(
        &mut self,
        message: ClientMessageEvent,
        out: &mut Vec<BackendEvent>,
    ) -> Result<(), XimError> {
        if message.window == self.server_window && message.type_ == self.atoms.xconnect {
            let client_window = message.data.as_data32()[0];
            if client_window == NONE {
                return Ok(());
            }
            // A client reconnecting with the same window replaces the old one.
            if let Some(index) = self
                .clients
                .iter()
                .position(|client| client.window == client_window)
            {
                self.remove_client(index, out);
            }
            let accept_window: Window = self.conn.generate_id()?;
            self.conn.create_window(
                COPY_DEPTH_FROM_PARENT,
                accept_window,
                self.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new().event_mask(EventMask::NO_EVENT),
            )?;
            // StructureNotify lets us drop a client whose application window
            // disappeared without a clean XIM Disconnect.
            let _ = self.conn.change_window_attributes(
                client_window,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
            );

            let id = self.next_client_id.max(1);
            self.next_client_id = id.wrapping_add(1).max(1);
            self.clients.push(Client {
                id,
                window: client_window,
                accept_window,
                opened: false,
                use_utf8: false,
                ics: Vec::new(),
                next_ic_id: 1,
            });

            let reply = ClientMessageEvent {
                response_type: CLIENT_MESSAGE_EVENT,
                format: 32,
                sequence: 0,
                window: client_window,
                type_: self.atoms.xconnect,
                data: [accept_window, 0, 0, XIM_CM_DATA_SIZE as u32, 0].into(),
            };
            self.conn
                .send_event(false, client_window, EventMask::NO_EVENT, reply)?;
            return Ok(());
        }

        if message.type_ != self.atoms.protocol {
            return Ok(());
        }
        let Some(client_index) = self
            .clients
            .iter()
            .position(|client| client.accept_window == message.window)
        else {
            return Ok(());
        };

        let payload = if message.format == 8 {
            let data = message.data.as_data8();
            xim_parser::read::<Request>(&data)?
        } else if message.format == 32 {
            let [length, atom, ..] = message.data.as_data32();
            if length < 4 || atom == NONE {
                return Ok(());
            }
            let reply = self
                .conn
                .get_property(
                    true,
                    message.window,
                    atom,
                    AtomEnum::ANY,
                    0,
                    length.div_ceil(4),
                )?
                .reply()?;
            let length = length as usize;
            if reply.value.len() < length {
                return Err(XimError::Protocol(format!(
                    "short XIM property: {} < {length}",
                    reply.value.len()
                )));
            }
            xim_parser::read::<Request>(&reply.value[..length])?
        } else {
            return Ok(());
        };

        if self.verbose {
            eprintln!("xwayland: XIM request {}", payload.name());
        }
        self.handle_request(client_index, payload, out)?;
        Ok(())
    }

    fn remove_client(&mut self, index: usize, out: &mut Vec<BackendEvent>) {
        let client = self.clients.remove(index);
        self.pending_keys
            .retain(|key| key.focus.client_id != client.id);
        if self
            .key_in_flight
            .is_some_and(|key| key.focus.client_id == client.id)
        {
            self.key_in_flight = None;
        }
        if self
            .sync_pending
            .is_some_and(|pending| pending.client_id == client.id)
        {
            self.sync_pending = None;
        }
        if let Some(focused) = self.focused {
            if focused.client_id == client.id {
                self.focused = None;
                if let Some(focus) = focus_from_client(&client, focused.ic_id) {
                    out.push(BackendEvent::FocusOut(focus));
                }
            }
        }
        let _ = self.conn.destroy_window(client.accept_window);
    }

    fn handle_request(
        &mut self,
        client_index: usize,
        request: Request,
        out: &mut Vec<BackendEvent>,
    ) -> Result<(), XimError> {
        let Some(client_id) = self.clients.get(client_index).map(|client| client.id) else {
            return Ok(());
        };
        match request {
            Request::Connect { .. } => {
                let reply = Request::ConnectReply {
                    server_major_protocol_version: 1,
                    server_minor_protocol_version: 0,
                };
                self.send_to_client(client_index, reply)?;
            }
            Request::Disconnect {} => {
                self.send_to_client(client_index, Request::DisconnectReply {})?;
                self.remove_client(client_index, out);
            }
            Request::Open { .. } => {
                if let Some(client) = self.clients.get_mut(client_index) {
                    client.opened = true;
                }
                self.send_to_client(
                    client_index,
                    Request::OpenReply {
                        input_method_id: client_id,
                        im_attrs: vec![xim_parser::attrs::QUERY_INPUT_STYLE],
                        ic_attrs: supported_ic_attrs(),
                    },
                )?;
            }
            Request::Close { input_method_id } => {
                let old_ics = if let Some(client) = self.clients.get_mut(client_index) {
                    client.opened = false;
                    std::mem::take(&mut client.ics)
                } else {
                    Vec::new()
                };
                let _ = old_ics;
                self.pending_keys
                    .retain(|key| key.focus.client_id != client_id);
                if self
                    .key_in_flight
                    .is_some_and(|key| key.focus.client_id == client_id)
                {
                    self.key_in_flight = None;
                }
                if self
                    .sync_pending
                    .is_some_and(|pending| pending.client_id == client_id)
                {
                    self.sync_pending = None;
                }
                if let Some(focused) = self.focused {
                    if focused.client_id == client_id {
                        self.focused = None;
                        if let Some(focus) =
                            focus_from_client(&self.clients[client_index], focused.ic_id)
                        {
                            out.push(BackendEvent::FocusOut(focus));
                        }
                    }
                }
                self.send_to_client(client_index, Request::CloseReply { input_method_id })?;
            }
            Request::QueryExtension {
                input_method_id, ..
            } => {
                self.send_to_client(
                    client_index,
                    Request::QueryExtensionReply {
                        input_method_id,
                        extensions: Vec::new(),
                    },
                )?;
            }
            Request::EncodingNegotiation {
                input_method_id,
                encodings,
                ..
            } => {
                let mut chosen = (-1i16, false);
                if let Some(index) = encodings
                    .iter()
                    .position(|name| name.starts_with("COMPOUND_TEXT"))
                {
                    chosen = (index as i16, false);
                } else if let Some(index) = encodings.iter().position(|name| name == "UTF8_STRING")
                {
                    chosen = (index as i16, true);
                }
                if let Some(client) = self.clients.get_mut(client_index) {
                    client.use_utf8 = chosen.1;
                }
                self.send_to_client(
                    client_index,
                    Request::EncodingNegotiationReply {
                        input_method_id,
                        category: 0,
                        index: chosen.0,
                    },
                )?;
            }
            Request::GetImValues {
                input_method_id,
                im_attributes,
            } => {
                let mut out_attrs = Vec::new();
                for id in im_attributes {
                    if xim_parser::attrs::get_name(id)
                        == Some(xim_parser::AttributeName::QueryInputStyle)
                    {
                        let value = xim_parser::write_to_vec(InputStyleList {
                            styles: supported_input_styles(),
                        });
                        out_attrs.push(xim_parser::Attribute { id, value });
                    }
                }
                self.send_to_client(
                    client_index,
                    Request::GetImValuesReply {
                        input_method_id,
                        im_attributes: out_attrs,
                    },
                )?;
            }
            Request::SetImValues {
                input_method_id, ..
            } => {
                self.send_to_client(client_index, Request::SetImValuesReply { input_method_id })?;
            }
            Request::CreateIc {
                input_method_id,
                ic_attributes,
            } => {
                let client = &mut self.clients[client_index];
                let mut ic_id = client.next_ic_id.max(1);
                while client.find_ic(ic_id).is_some() {
                    ic_id = ic_id.wrapping_add(1).max(1);
                }
                client.next_ic_id = ic_id.wrapping_add(1).max(1);
                let mut ic = InputContext::new(ic_id);
                ic.client_window = client.window;
                apply_ic_attributes(&mut ic, ic_attributes);
                client.ics.push(ic);

                self.send_to_client(
                    client_index,
                    Request::CreateIcReply {
                        input_method_id,
                        input_context_id: ic_id,
                    },
                )?;
                // fcitx5's xbd-imdkit sends both masks after CreateIc; the
                // complementary synchronous mask matches its default
                // non-synchronous event handling.
                self.send_to_client(
                    client_index,
                    Request::SetEventMask {
                        input_method_id,
                        input_context_id: ic_id,
                        forward_event_mask: FORWARD_KEY_EVENTS,
                        synchronous_event_mask: !FORWARD_KEY_EVENTS,
                    },
                )?;
            }
            Request::DestroyIc {
                input_method_id,
                input_context_id,
            } => {
                self.pending_keys.retain(|key| {
                    !(key.focus.client_id == client_id && key.focus.ic_id == input_context_id)
                });
                if self.key_in_flight.is_some_and(|key| {
                    key.focus.client_id == client_id && key.focus.ic_id == input_context_id
                }) {
                    self.key_in_flight = None;
                }
                if self.sync_pending.is_some_and(|pending| {
                    pending.client_id == client_id && pending.ic_id == input_context_id
                }) {
                    self.sync_pending = None;
                }
                if let Some(focused) = self.focused {
                    if focused.client_id == client_id && focused.ic_id == input_context_id {
                        self.focused = None;
                        if let Some(focus) =
                            focus_from_client(&self.clients[client_index], input_context_id)
                        {
                            out.push(BackendEvent::FocusOut(focus));
                        }
                    }
                }
                if let Some(client) = self.clients.get_mut(client_index) {
                    client.ics.retain(|ic| ic.id != input_context_id);
                }
                self.send_to_client(
                    client_index,
                    Request::DestroyIcReply {
                        input_method_id,
                        input_context_id,
                    },
                )?;
            }
            Request::SetIcValues {
                input_method_id,
                input_context_id,
                ic_attributes,
            } => {
                let before_spot = self.clients[client_index]
                    .find_ic(input_context_id)
                    .and_then(|ic| ic.spot.clone());
                if let Some(ic) = self.clients[client_index].find_ic_mut(input_context_id) {
                    apply_ic_attributes(ic, ic_attributes);
                }
                let anchor_changed = self.clients[client_index]
                    .find_ic(input_context_id)
                    .is_some_and(|ic| ic.spot.is_some() && ic.spot != before_spot);
                if anchor_changed && is_focused_ic(self.focused, client_id, input_context_id) {
                    if let Some(focus) =
                        focus_from_client(&self.clients[client_index], input_context_id)
                    {
                        out.push(BackendEvent::TextInput(focus));
                    }
                }
                self.send_to_client(
                    client_index,
                    Request::SetIcValuesReply {
                        input_method_id,
                        input_context_id,
                    },
                )?;
            }
            Request::GetIcValues {
                input_method_id,
                input_context_id,
                ic_attributes,
            } => {
                let mut out_attrs = Vec::new();
                if let Some(ic) = self.clients[client_index].find_ic(input_context_id) {
                    for id in ic_attributes {
                        match xim_parser::attrs::get_name(id) {
                            Some(xim_parser::AttributeName::FilterEvents) => {
                                out_attrs.push(xim_parser::Attribute {
                                    id,
                                    value: xim_parser::write_to_vec(FORWARD_KEY_EVENTS),
                                });
                            }
                            Some(xim_parser::AttributeName::InputStyle) => {
                                out_attrs.push(xim_parser::Attribute {
                                    id,
                                    value: xim_parser::write_to_vec(ic.style),
                                });
                            }
                            Some(xim_parser::AttributeName::ClientWindow) => {
                                out_attrs.push(xim_parser::Attribute {
                                    id,
                                    value: xim_parser::write_to_vec(ic.client_window),
                                });
                            }
                            Some(xim_parser::AttributeName::FocusWindow) => {
                                let window = if ic.focus_window != NONE {
                                    ic.focus_window
                                } else {
                                    ic.client_window
                                };
                                out_attrs.push(xim_parser::Attribute {
                                    id,
                                    value: xim_parser::write_to_vec(window),
                                });
                            }
                            _ => {}
                        }
                    }
                }
                self.send_to_client(
                    client_index,
                    Request::GetIcValuesReply {
                        input_method_id,
                        input_context_id,
                        ic_attributes: out_attrs,
                    },
                )?;
            }
            Request::SetIcFocus {
                input_method_id: _,
                input_context_id,
            } => {
                let focus = focus_from_client(&self.clients[client_index], input_context_id);
                if let Some(focus) = focus {
                    let focus_ref = FocusRef {
                        client_id: focus.client_id,
                        ic_id: focus.ic_id,
                    };
                    if self.focused != Some(focus_ref) {
                        self.focused = Some(focus_ref);
                        if let Some(ic) = self.clients[client_index].find_ic_mut(input_context_id) {
                            ic.window_geometry = None;
                        }
                        self.pending_keys.retain(|key| key.focus == focus);
                        if self.key_in_flight.is_some_and(|key| key.focus != focus) {
                            self.key_in_flight = None;
                        }
                        self.sync_pending = None;
                        out.push(BackendEvent::FocusIn(focus));
                    }
                }
            }
            Request::UnsetIcFocus {
                input_method_id: _,
                input_context_id,
            } => {
                if let Some(focused) = self.focused {
                    if focused.client_id == client_id && focused.ic_id == input_context_id {
                        self.focused = None;
                        self.pending_keys.clear();
                        self.key_in_flight = None;
                        if self.sync_pending.is_some_and(|pending| {
                            pending.client_id == client_id && pending.ic_id == input_context_id
                        }) {
                            self.sync_pending = None;
                        }
                        if let Some(focus) =
                            focus_from_client(&self.clients[client_index], input_context_id)
                        {
                            out.push(BackendEvent::FocusOut(focus));
                        }
                    }
                }
            }
            Request::ResetIc {
                input_method_id,
                input_context_id,
            } => {
                let focus = focus_from_client(&self.clients[client_index], input_context_id);
                self.pending_keys.retain(|key| {
                    key.focus.client_id != client_id || key.focus.ic_id != input_context_id
                });
                self.key_in_flight = None;
                if self.sync_pending.is_some_and(|pending| {
                    pending.client_id == client_id && pending.ic_id == input_context_id
                }) {
                    self.sync_pending = None;
                }
                if let Some(ic) = self.clients[client_index].find_ic_mut(input_context_id) {
                    ic.reset_preedit_state();
                }
                self.send_to_client(
                    client_index,
                    Request::ResetIcReply {
                        input_method_id,
                        input_context_id,
                        preedit_string: Vec::new(),
                    },
                )?;
                if let Some(focus) = focus {
                    out.push(BackendEvent::Reset(focus));
                }
            }
            Request::ForwardEvent {
                input_method_id: _,
                input_context_id,
                flag,
                serial_number,
                xev,
            } => {
                if self.verbose {
                    eprintln!(
                        "xwayland: ForwardEvent ic={input_context_id} flag={flag:?} detail={}",
                        xev.detail
                    );
                }
                let Some(focus) = focus_from_client(&self.clients[client_index], input_context_id)
                else {
                    return Ok(());
                };
                let focus_ref = FocusRef {
                    client_id,
                    ic_id: input_context_id,
                };
                if !is_focused_ic(self.focused, focus_ref.client_id, focus_ref.ic_id) {
                    // Only the focused input context owns text input.  Games
                    // and other X11 clients often keep an unfocused IC alive
                    // and still forward keys through it; echo those events
                    // unchanged so they never start composition or show the
                    // candidate popup when the user is not editing text.
                    let im_id = self.clients[client_index].id;
                    self.send_to_client(
                        client_index,
                        Request::ForwardEvent {
                            input_method_id: im_id,
                            input_context_id,
                            flag: ForwardEventFlag::empty(),
                            serial_number,
                            xev,
                        },
                    )?;
                    if flag.contains(ForwardEventFlag::SYNCHRONOUS) {
                        self.send_to_client(
                            client_index,
                            Request::SyncReply {
                                input_method_id: im_id,
                                input_context_id,
                            },
                        )?;
                    }
                    return Ok(());
                }
                let synchronous = flag.contains(ForwardEventFlag::SYNCHRONOUS);
                self.pending_keys.push_back(XimKeyEvent {
                    focus,
                    response_type: xev.response_type,
                    detail: xev.detail,
                    sequence: xev.sequence,
                    time: xev.time,
                    root: xev.root,
                    event: xev.event,
                    child: xev.child,
                    root_x: xev.root_x,
                    root_y: xev.root_y,
                    event_x: xev.event_x,
                    event_y: xev.event_y,
                    state: xev.state,
                    same_screen: xev.same_screen,
                    serial_number,
                    synchronous,
                });
            }
            Request::Sync {
                input_method_id,
                input_context_id,
            } => {
                // xcb-imdkit clients acknowledge synchronously flagged
                // server frames with XIM_SYNC rather than SyncReply.
                if self.sync_pending.is_some_and(|pending| {
                    pending.client_id == input_method_id && pending.ic_id == input_context_id
                }) {
                    self.sync_pending = None;
                }
                self.send_to_client(
                    client_index,
                    Request::SyncReply {
                        input_method_id,
                        input_context_id,
                    },
                )?;
            }
            Request::PreeditStartReply { .. }
            | Request::PreeditCaretReply { .. }
            | Request::Error { .. } => {}
            Request::SyncReply {
                input_method_id,
                input_context_id,
            } => {
                if self.sync_pending.is_some_and(|pending| {
                    pending.client_id == input_method_id && pending.ic_id == input_context_id
                }) {
                    self.sync_pending = None;
                }
            }
            Request::Geometry { .. } | Request::SetEventMask { .. } => {}
            _ => {}
        }
        Ok(())
    }

    fn send_to_client(&mut self, client_index: usize, request: Request) -> Result<(), XimError> {
        let Some(client) = self.clients.get(client_index) else {
            return Ok(());
        };
        let target = client.window;
        let size = request.size();
        let mut buffer = vec![0u8; size];
        xim_parser::write(&request, &mut buffer);
        if self.verbose {
            eprintln!(
                "xwayland: XIM send {} ({} bytes) to {target:#x}",
                request.name(),
                size
            );
        }
        if size <= XIM_CM_DATA_SIZE {
            let mut data = [0u8; XIM_CM_DATA_SIZE];
            data[..size].copy_from_slice(&buffer);
            let message = ClientMessageEvent {
                response_type: CLIENT_MESSAGE_EVENT,
                format: 8,
                sequence: 0,
                window: target,
                type_: self.atoms.protocol,
                data: data.into(),
            };
            self.conn
                .send_event(false, target, EventMask::NO_EVENT, message)?;
        } else {
            if self.data_atoms.is_empty() {
                return Err(XimError::Protocol("no property atoms available".to_owned()));
            }
            let atom = self.data_atoms[self.next_data_atom];
            self.next_data_atom = (self.next_data_atom + 1) % self.data_atoms.len();
            self.conn.change_property8(
                PropMode::REPLACE,
                target,
                atom,
                AtomEnum::STRING,
                &buffer,
            )?;
            let message = ClientMessageEvent {
                response_type: CLIENT_MESSAGE_EVENT,
                format: 32,
                sequence: 0,
                window: target,
                type_: self.atoms.protocol,
                data: [size as u32, atom, 0, 0, 0].into(),
            };
            self.conn
                .send_event(false, target, EventMask::NO_EVENT, message)?;
        }
        Ok(())
    }

    fn find_ic_indices(&self, focus: XimFocus) -> Option<(usize, usize)> {
        let client_index = self
            .clients
            .iter()
            .position(|client| client.id == focus.client_id)?;
        let ic_index = self.clients[client_index]
            .ics
            .iter()
            .position(|ic| ic.id == focus.ic_id)?;
        Some((client_index, ic_index))
    }

    /// Update the client-side preedit string for `focus`.  Empty text ends the
    /// preedit with `PreeditDone`; identical consecutive text is a no-op.
    pub fn set_preedit(&mut self, focus: XimFocus, text: &str) -> Result<(), XimError> {
        let Some((client_index, ic_index)) = self.find_ic_indices(focus) else {
            return Ok(());
        };
        {
            let ic = &self.clients[client_index].ics[ic_index];
            if ic.last_preedit == text {
                return Ok(());
            }
        }
        let wants_preedit_frames = self.clients[client_index].ics[ic_index]
            .style
            .contains(InputStyle::PREEDIT_CALLBACKS);
        if !wants_preedit_frames {
            // Position/Nothing/None styles expect the input method to draw
            // preedit itself (our candidate window does); libX11 answers
            // PreeditStart/PreeditDraw on an IC without callbacks with an
            // XIM_ERROR, so do not send protocol preedit frames there.
            let ic = &mut self.clients[client_index].ics[ic_index];
            ic.preedit_started = false;
            ic.prev_preedit_chars = 0;
            ic.last_preedit.clear();
            ic.last_preedit.push_str(text);
            return Ok(());
        }
        let use_utf8 = self.clients[client_index].use_utf8;
        let (started, prev_chars) = {
            let ic = &self.clients[client_index].ics[ic_index];
            (ic.preedit_started, ic.prev_preedit_chars)
        };
        let im_id = self.clients[client_index].id;
        let mut requests = Vec::with_capacity(3);
        let (next_started, next_prev) = if text.is_empty() {
            if started {
                requests.push(Request::PreeditDraw {
                    input_method_id: im_id,
                    input_context_id: focus.ic_id,
                    caret: 0,
                    chg_first: 0,
                    chg_length: prev_chars as i32,
                    status: PreeditDrawStatus::NO_STRING | PreeditDrawStatus::NO_FEEDBACK,
                    preedit_string: Vec::new(),
                    feedbacks: Vec::new(),
                });
                requests.push(Request::PreeditDone {
                    input_method_id: im_id,
                    input_context_id: focus.ic_id,
                });
            }
            (false, 0)
        } else {
            let chars = text.chars().count().min(u16::MAX as usize);
            if !started {
                requests.push(Request::PreeditStart {
                    input_method_id: im_id,
                    input_context_id: focus.ic_id,
                });
            }
            let encoded = encode_text(use_utf8, text);
            requests.push(Request::PreeditDraw {
                input_method_id: im_id,
                input_context_id: focus.ic_id,
                caret: chars as i32,
                chg_first: 0,
                chg_length: prev_chars as i32,
                status: PreeditDrawStatus::empty(),
                preedit_string: encoded,
                feedbacks: vec![Feedback::UNDERLINE; chars],
            });
            (true, chars)
        };
        {
            let ic = &mut self.clients[client_index].ics[ic_index];
            ic.preedit_started = next_started;
            ic.prev_preedit_chars = next_prev;
            ic.last_preedit.clear();
            ic.last_preedit.push_str(text);
        }
        for request in requests {
            self.send_to_client(client_index, request)?;
        }
        Ok(())
    }

    /// Commit `text` to the focused input context, ending any preedit first.
    pub fn commit(&mut self, focus: XimFocus, text: &str) -> Result<(), XimError> {
        let Some((client_index, ic_index)) = self.find_ic_indices(focus) else {
            return Ok(());
        };
        self.set_preedit(focus, "")?;
        let use_utf8 = self.clients[client_index].use_utf8;
        let im_id = self.clients[client_index].id;
        let ic_id = self.clients[client_index].ics[ic_index].id;
        let encoded = encode_text(use_utf8, text);
        self.send_to_client(
            client_index,
            Request::Commit {
                input_method_id: im_id,
                input_context_id: ic_id,
                data: CommitData::Chars {
                    commited: encoded,
                    // Ask the toolkit to acknowledge the commit before later
                    // forwarded events are delivered; this preserves commit
                    // ordering during fast typing (same choice as fcitx5's
                    // xcb-imdkit server).
                    syncronous: true,
                },
            },
        )?;
        self.sync_pending = Some(FocusRef {
            client_id: focus.client_id,
            ic_id: focus.ic_id,
        });
        Ok(())
    }

    /// Echo a key event unchanged back to the client.
    pub fn forward_key(&mut self, focus: XimFocus, event: &XimKeyEvent) -> Result<(), XimError> {
        let Some((client_index, _)) = self.find_ic_indices(focus) else {
            return Ok(());
        };
        let request = Request::ForwardEvent {
            input_method_id: self.clients[client_index].id,
            input_context_id: focus.ic_id,
            flag: ForwardEventFlag::SYNCHRONOUS,
            serial_number: event.serial_number,
            xev: event.to_xevent(),
        };
        self.send_to_client(client_index, request)?;
        self.sync_pending = Some(FocusRef {
            client_id: focus.client_id,
            ic_id: focus.ic_id,
        });
        Ok(())
    }

    /// Finish processing a forwarded key event, answering a synchronous
    /// `ForwardEvent` if the client requested one.
    pub fn key_handled(&mut self, event: &XimKeyEvent) -> Result<(), XimError> {
        self.key_in_flight = None;
        if !event.synchronous {
            return Ok(());
        }
        let Some((client_index, _)) = self.find_ic_indices(event.focus) else {
            return Ok(());
        };
        self.send_to_client(
            client_index,
            Request::SyncReply {
                input_method_id: self.clients[client_index].id,
                input_context_id: event.focus.ic_id,
            },
        )
    }

    /// Query the IC's caret anchor in root coordinates.  The client reports
    /// `XNSpotLocation` relative to the focus window; we translate it here so
    /// the daemon can position the candidate popup without knowing X11.
    pub fn cursor_anchor(&mut self, focus: XimFocus) -> Option<XimAnchor> {
        let (client_index, ic_index) = self.find_ic_indices(focus)?;
        let (source, cached_geometry, spot) = {
            let client = &self.clients[client_index];
            let ic = &client.ics[ic_index];
            let source = if ic.focus_window != NONE {
                ic.focus_window
            } else if ic.client_window != NONE {
                ic.client_window
            } else {
                client.window
            };
            (source, ic.window_geometry, ic.spot.clone())
        };
        let geometry = match cached_geometry {
            Some((window, x, y, width, height)) if window == source => Some((x, y, width, height)),
            _ => {
                let geometry = self
                    .conn
                    .get_geometry(source)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok());
                let translated = self
                    .conn
                    .translate_coordinates(source, self.root, 0, 0)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok());
                match (geometry, translated) {
                    (Some(geometry), Some(translated)) => {
                        let bounds = (
                            translated.dst_x as i32,
                            translated.dst_y as i32,
                            geometry.width,
                            geometry.height,
                        );
                        self.clients[client_index].ics[ic_index].window_geometry =
                            Some((source, bounds.0, bounds.1, bounds.2, bounds.3));
                        Some(bounds)
                    }
                    _ => None,
                }
            }
        };
        let Some((origin_x, origin_y, width, height)) = geometry else {
            return Some(XimAnchor::default());
        };
        let mut anchor = XimAnchor::default();
        if let Some(spot) = spot {
            anchor.spot = Some((origin_x + i32::from(spot.x), origin_y + i32::from(spot.y)));
        }
        if anchor.spot.is_none() {
            anchor.window_rect = Some((origin_x, origin_y, width, height));
        }
        Some(anchor)
    }
}

fn focus_from_client(client: &Client, ic_id: u16) -> Option<XimFocus> {
    let ic = client.find_ic(ic_id)?;
    Some(XimFocus {
        client_id: client.id,
        ic_id,
        input_style: ic.style,
        client_window: if ic.client_window != NONE {
            ic.client_window
        } else {
            client.window
        },
        focus_window: if ic.focus_window != NONE {
            ic.focus_window
        } else {
            client.window
        },
    })
}

fn is_focused_ic(focused: Option<FocusRef>, client_id: u16, ic_id: u16) -> bool {
    focused == Some(FocusRef { client_id, ic_id })
}

fn supported_input_styles() -> Vec<InputStyle> {
    // Position (over-the-spot) and Nothing (root) are server-drawn: our
    // candidate window shows the preedit line at the reported spot.  Callbacks
    // lets toolkits that implement on-the-spot preedit draw it themselves.
    vec![
        InputStyle::PREEDIT_POSITION | InputStyle::STATUS_NOTHING,
        InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING,
        InputStyle::PREEDIT_NOTHING | InputStyle::STATUS_NOTHING,
        InputStyle::PREEDIT_POSITION | InputStyle::STATUS_NONE,
        InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NONE,
        InputStyle::PREEDIT_NOTHING | InputStyle::STATUS_NONE,
        InputStyle::PREEDIT_NONE | InputStyle::STATUS_NOTHING,
        InputStyle::PREEDIT_NONE | InputStyle::STATUS_NONE,
    ]
}

fn supported_ic_attrs() -> Vec<Attr> {
    vec![
        xim_parser::attrs::INPUT_STYLE,
        xim_parser::attrs::CLIENTWIN,
        xim_parser::attrs::FOCUSWIN,
        xim_parser::attrs::FILTER_EVENTS,
        xim_parser::attrs::PREEDIT_ATTRIBUTES,
        xim_parser::attrs::STATUS_ATTRIBUTES,
        xim_parser::attrs::FONT_SET,
        xim_parser::attrs::AREA,
        xim_parser::attrs::AREA_NEEDED,
        xim_parser::attrs::COLOR_MAP,
        xim_parser::attrs::STD_COLOR_MAP,
        xim_parser::attrs::FOREGROUND,
        xim_parser::attrs::BACKGROUND,
        xim_parser::attrs::BACKGROUND_PIXMAP,
        xim_parser::attrs::SPOT_LOCATION,
        xim_parser::attrs::LINE_SPACE,
        xim_parser::attrs::SEPARATOR_OF_NESTED_LIST,
    ]
}

fn apply_ic_attributes(ic: &mut InputContext, attributes: Vec<xim_parser::Attribute>) {
    for attribute in attributes {
        apply_ic_attribute(ic, attribute);
    }
}

fn apply_ic_attribute(ic: &mut InputContext, attribute: xim_parser::Attribute) {
    if attribute.id == xim_parser::attrs::SEPARATOR_OF_NESTED_LIST.id {
        return;
    }
    match xim_parser::attrs::get_name(attribute.id) {
        Some(xim_parser::AttributeName::InputStyle) => {
            if let Ok(style) = xim_parser::read::<InputStyle>(&attribute.value) {
                ic.style = style;
                ic.has_style = true;
            }
        }
        Some(xim_parser::AttributeName::ClientWindow) => {
            if let Ok(window) = xim_parser::read::<Window>(&attribute.value) {
                if window != NONE {
                    ic.client_window = window;
                    ic.window_geometry = None;
                }
            }
        }
        Some(xim_parser::AttributeName::FocusWindow) => {
            if let Ok(window) = xim_parser::read::<Window>(&attribute.value) {
                ic.focus_window = window;
                ic.window_geometry = None;
            }
        }
        Some(xim_parser::AttributeName::PreeditAttributes) => {
            parse_nested_attributes(ic, &attribute.value);
        }
        Some(xim_parser::AttributeName::SpotLocation) => {
            if let Ok(point) = xim_parser::read::<XimPoint>(&attribute.value) {
                ic.spot = Some(point);
            }
        }
        Some(xim_parser::AttributeName::Area) => {
            if let Ok(area) = xim_parser::read::<xim_parser::Rectangle>(&attribute.value) {
                ic.area = Some(area);
            }
        }
        _ => {}
    }
}

fn parse_nested_attributes(ic: &mut InputContext, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        match xim_parser::read::<xim_parser::Attribute>(bytes) {
            Ok(attribute) => {
                let size = attribute.size();
                apply_ic_attribute(ic, attribute);
                if size == 0 || size > bytes.len() {
                    break;
                }
                bytes = &bytes[size..];
            }
            Err(_) => break,
        }
    }
}

fn encode_text(use_utf8: bool, text: &str) -> Vec<u8> {
    if use_utf8 {
        text.as_bytes().to_vec()
    } else {
        xim_ctext::utf8_to_compound_text(text)
    }
}

fn intern_atoms(conn: &RustConnection, names: &[&str]) -> Result<Vec<Atom>, XimError> {
    let cookies = names
        .iter()
        .map(|name| conn.intern_atom(false, name.as_bytes()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut atoms = Vec::with_capacity(cookies.len());
    for cookie in cookies {
        atoms.push(cookie.reply()?.atom);
    }
    Ok(atoms)
}

/// Parse `Xft.dpi` from the X11 `RESOURCE_MANAGER` property.
pub fn parse_xft_dpi_scale(resource_manager: &[u8]) -> Option<f64> {
    let text = String::from_utf8_lossy(resource_manager);
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Xft.dpi:") else {
            continue;
        };
        let value = rest.trim().parse::<f64>().ok()?;
        let scale = value / 96.0;
        if scale.is_finite() && (0.5..=8.0).contains(&scale) {
            return Some(scale);
        }
    }
    None
}

/// Read the server name requested by `XMODIFIERS=@im=<name>`, defaulting to
/// `miuni` when unset or malformed.
pub fn xim_name_from_env() -> String {
    if let Some(name) = std::env::var_os("MIUNI_XIM_NAME").filter(|value| !value.is_empty()) {
        return name.to_string_lossy().trim().to_owned();
    }
    if let Ok(value) = std::env::var("XMODIFIERS") {
        if let Some(name) = parse_xim_name(&value) {
            return name;
        }
    }
    "miuni".to_owned()
}

fn parse_xim_name(value: &str) -> Option<String> {
    let index = value.find("@im=")?;
    let rest = &value[index + 4..];
    let end = rest.find(['@', ',']).unwrap_or(rest.len());
    let name = rest[..end].trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xft_dpi_resource() {
        assert_eq!(parse_xft_dpi_scale(b"Xft.dpi:\t144\n"), Some(1.5));
        assert_eq!(parse_xft_dpi_scale(b"Xft.dpi:\t96\n"), Some(1.0));
        assert_eq!(parse_xft_dpi_scale(b"Xft.antialias: 1\n"), None);
        assert_eq!(parse_xft_dpi_scale(b"Xft.dpi: nonsense\n"), None);
    }

    #[test]
    fn encodes_and_decodes_commit_payload() {
        let encoded = encode_text(false, "你好");
        assert_eq!(xim_ctext::compound_text_to_utf8(&encoded).unwrap(), "你好");
        let encoded = encode_text(true, "你好");
        assert_eq!(encoded, "你好".as_bytes());
    }

    #[test]
    fn parses_spot_location_from_nested_attributes() {
        let nested = xim_parser::write_to_vec(xim_parser::Attribute {
            id: xim_parser::attrs::SPOT_LOCATION.id,
            value: xim_parser::write_to_vec(XimPoint { x: 12, y: 34 }),
        });
        let mut ic = InputContext::new(1);
        parse_nested_attributes(&mut ic, &nested);
        assert_eq!(ic.spot, Some(XimPoint { x: 12, y: 34 }));
    }

    #[test]
    fn only_focused_input_context_owns_forwarded_keys() {
        let focused = Some(FocusRef {
            client_id: 2,
            ic_id: 3,
        });
        assert!(is_focused_ic(focused, 2, 3));
        assert!(!is_focused_ic(focused, 2, 4));
        assert!(!is_focused_ic(focused, 1, 3));
        assert!(!is_focused_ic(None, 2, 3));
    }

    #[test]
    fn xim_name_defaults_to_miuni() {
        // Environment variables are process-global in tests, so only verify the
        // helper's parsing through a fresh child process if needed; here we
        // simply make sure the default path returns a non-empty string.
        assert!(!xim_name_from_env().is_empty());
        assert_eq!(parse_xim_name("@im=miuni"), Some("miuni".to_owned()));
        assert_eq!(
            parse_xim_name("@im=fcitx@locale=zh_CN"),
            Some("fcitx".to_owned())
        );
        assert_eq!(parse_xim_name("@im="), None);
        assert_eq!(parse_xim_name(""), None);
    }

    #[test]
    fn pixel_conversion_keeps_argb_and_blends_opaque_fallback() {
        let pixels = [0x80ff_8040u32, 0xff11_2233u32];
        let alpha = pixels_to_x11(&pixels, 2, 1, true, 0);
        assert_eq!(alpha.len(), 8);
        let first = u32::from_ne_bytes(alpha[..4].try_into().unwrap());
        assert_eq!(first, pixels[0]);

        let opaque = pixels_to_x11(&pixels, 2, 1, false, 0x0000_0000);
        assert_eq!(opaque.len(), 8);
        let first = u32::from_ne_bytes(opaque[..4].try_into().unwrap());
        // Alpha 128 blended over black: each channel is scaled by 128/255
        // and rounded (ff -> 80, 80 -> 40, 40 -> 20).
        assert_eq!(first & 0x00ff_ffff, 0x0080_4020);
        let second = u32::from_ne_bytes(opaque[4..].try_into().unwrap());
        assert_eq!(second, 0x0011_2233);
    }

    #[test]
    fn open_reply_contains_all_supported_ic_attributes() {
        let request = Request::OpenReply {
            input_method_id: 1,
            im_attrs: vec![xim_parser::attrs::QUERY_INPUT_STYLE],
            ic_attrs: supported_ic_attrs(),
        };
        let bytes = xim_parser::write_to_vec(&request);
        let u16_at = |offset: usize| u16::from_ne_bytes([bytes[offset], bytes[offset + 1]]);
        let im_len = u16_at(6) as usize;
        let ic_len_offset = 8 + im_len;
        assert_eq!(ic_len_offset % 4, 0);
        let ic_len = u16_at(ic_len_offset) as usize;
        let mut offset = ic_len_offset + 4;
        let end = offset + ic_len;
        let mut names = Vec::new();
        while offset + 6 <= end {
            let name_len = u16_at(offset + 4) as usize;
            let name = std::str::from_utf8(&bytes[offset + 6..offset + 6 + name_len])
                .unwrap()
                .to_owned();
            names.push(name);
            let size = 6 + name_len;
            let pad = (4 - size % 4) % 4;
            offset += size + pad;
        }
        assert_eq!(offset, end, "walked the whole IC attribute list");
        for expected in [
            "inputStyle",
            "clientWindow",
            "focusWindow",
            "filterEvents",
            "preeditAttributes",
            "spotLocation",
            "separatorofNestedList",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}: {names:?}"
            );
        }
    }
}
