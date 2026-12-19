//! Lightweight X11 candidate window used by the XIM frontend.
//!
//! The window is created lazily the first time XIM has candidates to show.
//! While XWayland is idle this module owns no extra threads, timers or
//! surfaces: X11 events arrive on the same socket as the XIM protocol and are
//! handled by the daemon's existing event loop.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ColormapAlloc, ConfigureWindowAux, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask,
    Gcontext, ImageFormat, StackMode, VisualClass, Window, WindowClass,
};
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT};

use crate::{XimBackend, XimError};

/// Pointer events delivered from the X11 candidate window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupEvent {
    Motion {
        x: i16,
        y: i16,
    },
    ButtonPress {
        button: u8,
        x: i16,
        y: i16,
    },
    /// The compositor dismissed the popup (for example because the user
    /// clicked outside of it). XWayland unmapped the window behind our back.
    Dismissed,
}

#[derive(Clone, Copy, Debug)]
struct VisualChoice {
    depth: u8,
    visual: u32,
    colormap: Option<u32>,
    has_alpha: bool,
}

pub(crate) struct PopupState {
    window: Option<Window>,
    gc: Option<Gcontext>,
    visual: VisualChoice,
    mapped: bool,
    /// Set while we unmap the window ourselves so the resulting
    /// `UnmapNotify` is not mistaken for a compositor dismissal.
    unmap_requested: bool,
    width: u16,
    height: u16,
    image: Vec<u32>,
    background_rgb: u32,
}

impl PopupState {
    pub(crate) fn new(screen: &x11rb::protocol::xproto::Screen) -> Self {
        Self {
            window: None,
            gc: None,
            visual: choose_visual(screen),
            mapped: false,
            unmap_requested: false,
            width: 0,
            height: 0,
            image: Vec::new(),
            background_rgb: 0,
        }
    }
}

fn choose_visual(screen: &x11rb::protocol::xproto::Screen) -> VisualChoice {
    // Prefer a 32-bit TrueColor visual so the Material 3 rounded corners stay
    // transparent under XWayland. Fall back to the root visual (opaque).
    let mut alpha_depth = None;
    for depth in &screen.allowed_depths {
        if depth.depth != 32 {
            continue;
        }
        for visual in &depth.visuals {
            if visual.class == VisualClass::TRUE_COLOR {
                alpha_depth = Some(visual.visual_id);
                break;
            }
        }
        if alpha_depth.is_some() {
            break;
        }
    }
    if let Some(visual) = alpha_depth {
        return VisualChoice {
            depth: 32,
            visual,
            colormap: Some(0),
            has_alpha: true,
        };
    }
    VisualChoice {
        depth: screen.root_depth,
        visual: screen.root_visual,
        colormap: None,
        has_alpha: false,
    }
}

impl XimBackend {
    /// Show or update the X11 candidate window at root coordinates
    /// `(x, y)` (physical XWayland pixels).
    ///
    /// `pixels` is moved into the backend so an `Expose` can repaint without
    /// asking the input engine to render again.
    pub fn show_popup(
        &mut self,
        x: i32,
        y: i32,
        width: u16,
        height: u16,
        pixels: Vec<u32>,
        background_rgb: u32,
    ) -> Result<(), XimError> {
        let width = width.max(1);
        let height = height.max(1);
        self.popup.background_rgb = background_rgb & 0x00ff_ffff;

        if self.popup.window.is_none() {
            self.create_popup_window(width, height)?;
        }
        if self.popup.width != width || self.popup.height != height {
            self.popup.image.clear();
        }
        self.popup.width = width;
        self.popup.height = height;
        self.popup.image = pixels;
        self.popup.image.resize(width as usize * height as usize, 0);

        let window = self.popup.window.expect("popup window created above");
        let x = i16::try_from(x).unwrap_or(i16::MAX);
        let y = i16::try_from(y).unwrap_or(i16::MAX);
        let aux = ConfigureWindowAux::new()
            .x(x as i32)
            .y(y as i32)
            .width(width as u32)
            .height(height as u32)
            .stack_mode(StackMode::ABOVE);
        self.conn.configure_window(window, &aux)?;
        self.put_popup_image()?;
        if !self.popup.mapped {
            self.popup.unmap_requested = false;
            self.conn.map_window(window)?;
            self.popup.mapped = true;
        }
        Ok(())
    }

    /// Hide the candidate window without destroying its X11 resources, so
    /// the next composition does not have to allocate a new window.
    pub fn hide_popup(&mut self) {
        self.popup.image.clear();
        self.popup.width = 0;
        self.popup.height = 0;
        if !self.popup.mapped {
            return;
        }
        let Some(window) = self.popup.window else {
            return;
        };
        self.popup.unmap_requested = true;
        self.popup.mapped = false;
        let _ = self.conn.unmap_window(window);
    }

    fn create_popup_window(&mut self, width: u16, height: u16) -> Result<(), XimError> {
        let screen = &self.conn.setup().roots[self.screen_num];
        let window: Window = self.conn.generate_id()?;
        let gc: Gcontext = self.conn.generate_id()?;
        self.popup.visual = choose_visual(screen);

        let mut aux = CreateWindowAux::new()
            .override_redirect(1u32)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::POINTER_MOTION
                    | EventMask::BUTTON_PRESS
                    | EventMask::STRUCTURE_NOTIFY,
            )
            .background_pixel(0u32)
            .border_pixel(0u32);
        let (depth, visual) = if self.popup.visual.has_alpha {
            // 32-bit visuals may need a private colormap, but XWayland's
            // ARGB visual uses the same default colormap and allocating a
            // ColormapAlloc::NONE one is harmless and portable.
            let colormap: u32 = self.conn.generate_id()?;
            self.conn.create_colormap(
                ColormapAlloc::NONE,
                colormap,
                screen.root,
                self.popup.visual.visual,
            )?;
            self.popup.visual.colormap = Some(colormap);
            aux = aux.colormap(colormap);
            (32u8, self.popup.visual.visual)
        } else {
            (COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT)
        };

        self.conn.create_window(
            depth,
            window,
            screen.root,
            0,
            0,
            width.max(1),
            height.max(1),
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &aux,
        )?;
        self.conn
            .create_gc(gc, window, &CreateGCAux::new().foreground(0u32))?;
        self.popup.window = Some(window);
        self.popup.gc = Some(gc);
        Ok(())
    }

    fn put_popup_image(&self) -> Result<(), XimError> {
        let (Some(window), Some(gc)) = (self.popup.window, self.popup.gc) else {
            return Ok(());
        };
        if self.popup.width == 0 || self.popup.height == 0 {
            return Ok(());
        }
        let depth = if self.popup.visual.has_alpha {
            32
        } else {
            self.popup.visual.depth
        };
        let data = pixels_to_x11(
            &self.popup.image,
            self.popup.width,
            self.popup.height,
            self.popup.visual.has_alpha,
            self.popup.background_rgb,
        );
        self.conn.put_image(
            ImageFormat::Z_PIXMAP,
            window,
            gc,
            self.popup.width,
            self.popup.height,
            0,
            0,
            0,
            depth,
            &data,
        )?;
        Ok(())
    }

    pub(crate) fn handle_popup_x11_event(
        &mut self,
        event: &x11rb::protocol::Event,
        out: &mut Vec<crate::BackendEvent>,
    ) -> bool {
        let Some(popup_win) = self.popup.window else {
            return false;
        };
        match event {
            x11rb::protocol::Event::Expose(e) if e.window == popup_win => {
                if self.popup.mapped && e.count == 0 {
                    let _ = self.put_popup_image();
                }
                true
            }
            x11rb::protocol::Event::MotionNotify(e) if e.event == popup_win => {
                out.push(crate::BackendEvent::Popup(PopupEvent::Motion {
                    x: e.event_x,
                    y: e.event_y,
                }));
                true
            }
            x11rb::protocol::Event::ButtonPress(e) if e.event == popup_win => {
                out.push(crate::BackendEvent::Popup(PopupEvent::ButtonPress {
                    button: e.detail,
                    x: e.event_x,
                    y: e.event_y,
                }));
                true
            }
            x11rb::protocol::Event::UnmapNotify(e) if e.window == popup_win => {
                let was_mapped = self.popup.mapped;
                self.popup.mapped = false;
                if self.popup.unmap_requested {
                    self.popup.unmap_requested = false;
                } else if was_mapped || !self.popup.image.is_empty() {
                    self.popup.image.clear();
                    self.popup.width = 0;
                    self.popup.height = 0;
                    out.push(crate::BackendEvent::Popup(PopupEvent::Dismissed));
                }
                true
            }
            _ => false,
        }
    }
}

/// Convert straight ARGB pixels into an X11 ZPixmap byte buffer.
///
/// XWayland's ARGB visual keeps the alpha channel (for translucent rounded
/// corners). Opaque fallback visuals composite the anti-aliased edges over
/// `background_rgb` so the candidate panel never shows black corners.
pub fn pixels_to_x11(
    pixels: &[u32],
    width: u16,
    height: u16,
    has_alpha: bool,
    background_rgb: u32,
) -> Vec<u8> {
    let count = width as usize * height as usize;
    let mut out = Vec::with_capacity(count * 4);
    for &pixel in pixels.iter().take(count) {
        if has_alpha {
            out.extend_from_slice(&pixel.to_ne_bytes());
        } else {
            let alpha = (pixel >> 24) & 0xff;
            let blend = |shift: u32| -> u32 {
                let fg = (pixel >> shift) & 0xff;
                let bg = (background_rgb >> shift) & 0xff;
                ((fg * alpha + bg * (255 - alpha) + 127) / 255) & 0xff
            };
            let rgb = (blend(16) << 16) | (blend(8) << 8) | blend(0);
            out.extend_from_slice(&rgb.to_ne_bytes());
        }
    }
    // Pad any missing pixels (should only happen if the image was resized
    // concurrently) with transparent/background pixels.
    let written = out.len() / 4;
    let fill_pixel: u32 = if has_alpha { 0 } else { background_rgb };
    for _ in written..count {
        out.extend_from_slice(&fill_pixel.to_ne_bytes());
    }
    out
}

/// Wait for pending X11 requests to leave our socket.  Kept separate from the
/// request builders so a batch of XIM replies (preedit + commit + popup) is
/// flushed with a single write syscall.
pub(crate) fn flush_connection(
    conn: &impl Connection,
) -> Result<(), x11rb::errors::ConnectionError> {
    conn.flush()
}
