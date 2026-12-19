//! Event-driven XWayland/XIM runtime owned by the daemon.
//!
//! The backend is only created when an X11 display is reachable.  When the
//! connection dies (for example XWayland restarts) a low-frequency backoff
//! timer requests a reconnect.  While connected, the X11 socket is folded into
//! the daemon's existing `poll()` alongside the Wayland socket, so native
//! Wayland input pays no per-key cost and XWayland adds no extra thread.

use std::time::{Duration, Instant};

use miuni_xim::{BackendEvent, XimBackend, XimError, XimKeyEvent};

const INITIAL_RETRY: Duration = Duration::from_secs(2);
const MAX_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct XWaylandOptions {
    pub enabled: bool,
    pub im_name: Option<String>,
    pub verbose: bool,
}

impl XWaylandOptions {
    pub fn from_args(args: &[String], verbose: bool) -> Result<Self, String> {
        let mut enabled = true;
        let mut im_name = None;
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--no-xwayland" => enabled = false,
                "--xim-name" => {
                    index += 1;
                    let value = args
                        .get(index)
                        .ok_or("--xim-name needs a non-empty server name")?;
                    let value = value.trim();
                    if value.is_empty() {
                        return Err("--xim-name needs a non-empty server name".to_owned());
                    }
                    im_name = Some(value.to_owned());
                }
                _ => {}
            }
            index += 1;
        }
        if std::env::var("MIUNI_NO_XWAYLAND").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        }) {
            enabled = false;
        }
        Ok(Self {
            enabled,
            im_name,
            verbose,
        })
    }
}

pub struct XWaylandRuntime {
    enabled: bool,
    im_name: String,
    verbose: bool,
    backend: Option<XimBackend>,
    retry_at: Option<Instant>,
    retry_delay: Duration,
    reported_unavailable: bool,
    reported_in_use: bool,
    reported_no_display: bool,
}

impl XWaylandRuntime {
    pub fn new(options: &XWaylandOptions, verbose: bool) -> Self {
        let im_name = options
            .im_name
            .clone()
            .unwrap_or_else(miuni_xim::xim_name_from_env);
        Self {
            enabled: options.enabled,
            im_name,
            verbose: verbose || options.verbose,
            backend: None,
            retry_at: if options.enabled {
                Some(Instant::now())
            } else {
                None
            },
            retry_delay: INITIAL_RETRY,
            reported_unavailable: false,
            reported_in_use: false,
            reported_no_display: false,
        }
    }

    pub fn backend(&self) -> Option<&XimBackend> {
        self.backend.as_ref()
    }

    pub fn backend_mut(&mut self) -> Option<&mut XimBackend> {
        self.backend.as_mut()
    }

    pub fn fd(&self) -> Option<std::os::fd::RawFd> {
        self.backend.as_ref().map(XimBackend::fd)
    }

    pub fn set_verbose(&mut self, verbose: bool) {
        self.verbose = verbose;
    }

    /// Attempt the initial / retry connection when its deadline has elapsed.
    pub fn ensure_connected(&mut self) {
        if !self.enabled || self.backend.is_some() {
            return;
        }
        let now = Instant::now();
        if self.retry_at.is_some_and(|at| now < at) {
            return;
        }
        let display = std::env::var("DISPLAY")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let Some(display) = display else {
            // The environment of a running process cannot gain DISPLAY later;
            // a pure-Wayland session should stay completely idle.
            if self.verbose && !self.reported_no_display {
                eprintln!("xwayland: DISPLAY is not set; XWayland input not started");
                self.reported_no_display = true;
            }
            self.enabled = false;
            self.retry_at = None;
            return;
        };
        match XimBackend::connect(Some(&display), &self.im_name, self.verbose) {
            Ok(backend) => {
                println!(
                    "xwayland: XIM server ready (@server={}, DISPLAY={display})",
                    self.im_name
                );
                self.backend = Some(backend);
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY;
                self.reported_unavailable = false;
                self.reported_in_use = false;
            }
            Err(error) => {
                if matches!(error, XimError::NameInUse(_)) {
                    if !self.reported_in_use {
                        eprintln!(
                            "xwayland: {error}; XWayland input stays disabled while \
                             another input method owns that name"
                        );
                        self.reported_in_use = true;
                    }
                    self.retry_delay = MAX_RETRY;
                } else {
                    if !self.reported_unavailable {
                        eprintln!("xwayland: XIM unavailable ({error}); retrying in background");
                    }
                    self.reported_unavailable = true;
                    let delay = self.retry_delay;
                    self.retry_delay = (delay * 2).min(MAX_RETRY);
                    self.retry_at = Some(now + delay);
                    return;
                }
                self.retry_at = Some(now + self.retry_delay);
            }
        }
    }

    /// Drain pending X11/XIM events.  A lost connection is dropped and
    /// scheduled for reconnect; no error needs to disturb the Wayland loop.
    pub fn poll_events(&mut self) -> Vec<BackendEvent> {
        let result = self.backend.as_mut().map(|backend| backend.poll_events());
        match result {
            Some(Ok(events)) => events,
            Some(Err(error)) => {
                self.disconnect(&error.to_string());
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    pub fn next_key_event(&mut self) -> Option<XimKeyEvent> {
        self.backend.as_mut()?.next_key_event()
    }

    pub fn key_handled(&mut self, event: &XimKeyEvent) {
        if let Some(backend) = self.backend.as_mut() {
            if let Err(error) = backend.key_handled(event) {
                if self.verbose {
                    eprintln!("xwayland: cannot acknowledge key event: {error}");
                }
            }
        }
    }

    pub fn flush(&mut self) {
        if let Some(backend) = self.backend.as_mut() {
            if let Err(error) = backend.flush() {
                if self.verbose {
                    eprintln!("xwayland: flush failed: {error}");
                }
            }
        }
    }

    pub fn retry_timeout(&self) -> Option<Duration> {
        if !self.enabled || self.backend.is_some() {
            return None;
        }
        Some(self.retry_at.map_or(Duration::ZERO, |at| {
            at.saturating_duration_since(Instant::now())
        }))
    }

    pub fn disconnect(&mut self, reason: &str) {
        if self.backend.take().is_some() && self.verbose {
            eprintln!("xwayland: X11 connection closed ({reason}); will reconnect");
        }
        self.retry_delay = INITIAL_RETRY;
        self.retry_at = Some(Instant::now() + self.retry_delay);
        self.reported_unavailable = true;
    }

    /// The XIM selection was replaced by another server; stop trying to own
    /// the name instead of fighting over it.
    pub fn selection_lost(&mut self) {
        if self.backend.take().is_some() {
            eprintln!(
                "xwayland: XIM name @server={} was taken over by another process; \
                 XWayland input disabled",
                self.im_name
            );
        }
        self.enabled = false;
        self.retry_at = None;
    }
}
