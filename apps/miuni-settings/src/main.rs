//! Miuni settings — GTK4 + libadwaita, Wayland only.

mod app;
mod platform;
mod ui;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
