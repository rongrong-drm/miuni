//! Application entry: backend guard, actions, accelerators and style.

use std::time::Instant;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use miuni_config::Config;

use crate::ui::controller::SettingsController;
use crate::ui::window::MiuniWindow;
use miuni_settings_core::settings::SettingsModel;

pub const APP_ID: &str = "io.github.miuni.Settings";
pub const GETTEXT_DOMAIN: &str = "miuni-settings";
const RESOURCE_PREFIX: &str = "/io/github/miuni/Settings";

pub fn run() -> glib::ExitCode {
    let start = Instant::now();

    // Hard requirement: Wayland only. This must run before GTK initializes.
    gdk::set_allowed_backends("wayland");

    let _ = gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    if let Some(directory) = locale_directory() {
        let _ = gettextrs::bindtextdomain(GETTEXT_DOMAIN, directory);
    }
    let _ = gettextrs::textdomain(GETTEXT_DOMAIN);

    register_resources().expect("failed to register bundled resources");

    let application = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::empty())
        .build();

    install_actions(&application);
    install_accels(&application);

    application.connect_startup(|_| install_style());
    application.connect_activate(move |application| activate(application, start));
    application.run()
}

fn locale_directory() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("MIUNI_LOCALEDIR") {
        return Some(std::path::PathBuf::from(path));
    }
    if std::env::var_os("FLATPAK_ID").is_some() {
        return Some(std::path::PathBuf::from("/app/share/locale"));
    }
    None
}

fn register_resources() -> anyhow::Result<()> {
    gio::resources_register_include!("resources.gresource")?;
    Ok(())
}

fn activate(application: &adw::Application, start: Instant) {
    let Some(display) = gdk::Display::default() else {
        eprintln!(
            "{}",
            gettext("无法连接到 Wayland 显示服务器；本程序不支持 X11。")
        );
        application.quit();
        return;
    };

    if display
        .downcast_ref::<gdk4_wayland::WaylandDisplay>()
        .is_none()
    {
        present_wayland_required(application);
        return;
    }

    if let Some(window) = application.active_window() {
        window.present();
        return;
    }

    let path =
        Config::default_config_path().unwrap_or_else(|| std::path::PathBuf::from("config.toml"));
    let model = SettingsModel::load(path);
    let controller = SettingsController::new(model);
    let window = MiuniWindow::new(application, controller);

    if std::env::var_os("MIUNI_TRACE_FRAMES").is_some() {
        let probe_window = window.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            probe_window.start_frame_probe();
        });
    }

    if std::env::var_os("MIUNI_TRACE_STARTUP").is_some() {
        window.connect_map(move |_| {
            glib::idle_add_local_once(move || {
                eprintln!(
                    "miuni-settings: first frame {} ms",
                    start.elapsed().as_millis()
                );
            });
        });
    }

    window.present();
}

/// A minimal window that explains why the application cannot run.
fn present_wayland_required(application: &adw::Application) {
    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title(gettext("Miuni 设置"))
        .default_width(460)
        .default_height(200)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading(gettext("需要 Wayland 会话"))
        .body(gettext(
            "Miuni 设置只支持 Wayland，并且针对 niri 的平铺布局设计。请从 Wayland 会话启动，不要使用 X11 或 XWayland。",
        ))
        .build();
    dialog.add_response("quit", &gettext("退出"));
    dialog.set_default_response(Some("quit"));
    dialog.set_close_response("quit");
    dialog.connect_response(
        None,
        glib::clone!(
            #[weak]
            window,
            move |_, _| window.close()
        ),
    );
    dialog.present(Some(&window));
    window.present();
}

fn install_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_resource(&format!("{RESOURCE_PREFIX}/style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    gtk::IconTheme::for_display(&display).add_resource_path(&format!("{RESOURCE_PREFIX}/icons"));
    gtk::Window::set_default_icon_name(APP_ID);
    if let Some(settings) = gtk::Settings::default() {
        // niri is a scrolling tiling compositor: minimize/maximize would be
        // meaningless requests, so the window only offers Close.
        settings.set_gtk_decoration_layout(Some(":close"));
    }

    // libadwaita follows the system colour scheme through StyleManager. Reparse
    // our named-colour CSS when the scheme flips so custom classes stay in sync.
    let provider_for_theme = provider.clone();
    adw::StyleManager::default().connect_dark_notify(move |_| {
        provider_for_theme.load_from_resource(&format!("{RESOURCE_PREFIX}/style.css"));
    });
}

fn install_accels(application: &adw::Application) {
    for (action, accels) in [
        ("app.save", vec!["<Control>s"]),
        ("app.reload", vec!["<Control>r", "F5"]),
        ("app.undo", vec!["<Control>z"]),
        ("app.focus-search", vec!["<Control>f"]),
        ("app.toggle-sidebar", vec!["F9"]),
        ("app.about", vec!["F1"]),
        ("app.back", vec!["<Alt>Left"]),
        ("app.quit", vec!["<Control>q"]),
        ("app.close", vec!["Escape"]),
    ] {
        application.set_accels_for_action(action, &accels);
    }
}

fn active_window(application: &adw::Application) -> Option<MiuniWindow> {
    application.active_window().and_downcast::<MiuniWindow>()
}

fn install_actions(application: &adw::Application) {
    for (name, handler) in [
        (
            "save",
            Box::new(|window: &MiuniWindow| {
                window.save();
            }) as Box<dyn Fn(&MiuniWindow)>,
        ),
        ("reload", Box::new(|window: &MiuniWindow| window.reload())),
        (
            "preview-config",
            Box::new(|window: &MiuniWindow| window.preview_config()),
        ),
        ("reset", Box::new(|window: &MiuniWindow| window.reset())),
        ("undo", Box::new(|window: &MiuniWindow| window.undo())),
        (
            "toggle-sidebar",
            Box::new(|window: &MiuniWindow| window.toggle_sidebar()),
        ),
        (
            "focus-search",
            Box::new(|window: &MiuniWindow| window.focus_search()),
        ),
        ("back", Box::new(|window: &MiuniWindow| window.go_back())),
        ("close", Box::new(|window: &MiuniWindow| window.close())),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[weak]
            application,
            move |_, _| {
                if let Some(window) = active_window(&application) {
                    handler(&window);
                }
            }
        ));
        application.add_action(&action);
    }

    let quit = gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        application,
        move |_, _| {
            // Route quitting through the window so unsaved changes still get
            // the save/discard prompt; closing the last window quits.
            if let Some(window) = active_window(&application) {
                window.close();
            } else {
                application.quit();
            }
        }
    ));
    application.add_action(&quit);

    let about = gio::SimpleAction::new("about", None);
    about.connect_activate(glib::clone!(
        #[weak]
        application,
        move |_, _| {
            if let Some(window) = active_window(&application) {
                show_about(&window);
            }
        }
    ));
    application.add_action(&about);

    let toast = gio::SimpleAction::new("toast", Some(glib::VariantTy::STRING));
    toast.connect_activate(glib::clone!(
        #[weak]
        application,
        move |_, parameter| {
            if let (Some(window), Some(message)) = (
                active_window(&application),
                parameter.and_then(|value| value.get::<String>()),
            ) {
                window.show_toast(&message, false);
            }
        }
    ));
    application.add_action(&toast);
}

#[allow(deprecated)]
fn show_about(window: &MiuniWindow) {
    let about = adw::AboutWindow::builder()
        .application_name(gettext("Miuni 设置"))
        .application_icon(APP_ID)
        .developer_name(gettext("Miuni 贡献者"))
        .version(env!("CARGO_PKG_VERSION"))
        .website("https://github.com/miuni/miuni")
        .issue_url("https://github.com/miuni/miuni/issues")
        .license_type(gtk::License::MitX11)
        .developers(vec!["Miuni contributors".to_owned()])
        .copyright("© 2026 Miuni contributors")
        .comments(gettext(
            "候选字体：MiSans（Xiaomi）、Noto Sans CJK JP（Google），缺字回退落尘无衬（Lorchin Sans，WTFPL）。字体文件随应用安装到系统字体目录。",
        ))
        .build();
    about.set_transient_for(Some(window));
    about.set_modal(true);
    about.present();
}
