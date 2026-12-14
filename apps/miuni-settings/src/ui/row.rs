//! Binding helpers shared by the settings pages.

use adw::prelude::*;
use gtk::{gio, glib};

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::labels;
use miuni_settings_core::value::{color_to_rgba, format_color, parse_color, rgba_to_color};

pub fn bind_switch(row: &adw::SwitchRow, controller: &SettingsController, path: &'static str) {
    labels::apply_row(row, path);
    row.set_active(controller.get_bool(path));
    row.connect_active_notify(glib::clone!(
        #[weak]
        controller,
        move |row| {
            if controller.get_bool(path) != row.is_active() {
                controller.set_bool(path, row.is_active());
            }
        }
    ));
}

pub fn refresh_switch(row: &adw::SwitchRow, controller: &SettingsController, path: &str) {
    let active = controller.get_bool(path);
    if row.is_active() != active {
        row.set_active(active);
    }
}

/// Text rows commit on Enter or focus loss (`AdwEntryRow::apply`), so partial
/// input never produces a validation toast on every keystroke.
pub fn bind_entry(row: &adw::EntryRow, controller: &SettingsController, path: &'static str) {
    labels::apply_row(row, path);
    refresh_entry(row, controller, path);
    row.connect_apply(glib::clone!(
        #[weak]
        controller,
        move |row| {
            let text = row.text().to_string();
            if controller.get_text(path) != text {
                controller.set_text(path, text);
            }
        }
    ));
}

pub fn refresh_entry(row: &adw::EntryRow, controller: &SettingsController, path: &str) {
    let text = controller.get_text(path);
    if row.text() != text {
        row.set_text(&text);
    }
}

pub fn bind_combo(
    row: &adw::ComboRow,
    controller: &SettingsController,
    path: &'static str,
    options: Vec<(&'static str, String)>,
) {
    labels::apply_row(row, path);
    let labels: Vec<&str> = options.iter().map(|(_, label)| label.as_str()).collect();
    row.set_model(Some(&gtk::StringList::new(&labels)));
    refresh_combo(row, controller, path, &options);
    row.connect_selected_notify(glib::clone!(
        #[weak]
        controller,
        move |row| {
            let index = row.selected() as usize;
            if let Some((value, _)) = options.get(index) {
                if controller.get_text(path) != *value {
                    controller.set_text(path, *value);
                }
            }
        }
    ));
}

pub fn refresh_combo(
    row: &adw::ComboRow,
    controller: &SettingsController,
    path: &str,
    options: &[(&'static str, String)],
) {
    let current = controller.get_text(path);
    let index = options
        .iter()
        .position(|(value, _)| *value == current)
        .unwrap_or(0) as u32;
    if row.selected() != index {
        row.set_selected(index);
    }
}

pub fn bind_spin(row: &adw::SpinRow, controller: &SettingsController, path: &'static str) {
    labels::apply_row(row, path);
    let spec = miuni_config::find_spec(path);
    let (minimum, maximum, step) = match spec.map(|spec| spec.kind) {
        Some(miuni_config::OptionKind::Integer { min, max }) => (min as f64, max as f64, 1.0),
        Some(miuni_config::OptionKind::Float { min, max }) => (min, max, 0.05),
        _ => (0.0, 100.0, 1.0),
    };
    let digits = match spec.map(|spec| spec.kind) {
        Some(miuni_config::OptionKind::Float { .. }) => 2,
        _ => 0,
    };
    row.set_digits(digits);
    row.set_adjustment(Some(&gtk::Adjustment::new(
        controller.get_number(path),
        minimum,
        maximum,
        step,
        1.0,
        0.0,
    )));
    refresh_spin(row, controller, path);
    row.connect_value_notify(glib::clone!(
        #[weak]
        controller,
        move |row| {
            if digits == 0 {
                let value = row.value().round() as i64;
                if controller.get_integer(path) != value {
                    controller.set_integer(path, value);
                }
            } else {
                let value = row.value();
                if (controller.get_float(path) - value).abs() > f64::EPSILON {
                    controller.set_float(path, value);
                }
            }
        }
    ));
}

pub fn refresh_spin(row: &adw::SpinRow, controller: &SettingsController, path: &str) {
    let value = controller.get_number(path);
    if (row.value() - value).abs() > f64::EPSILON {
        row.set_value(value);
    }
}

pub fn bind_color(
    button: &gtk::ColorDialogButton,
    controller: &SettingsController,
    path: &'static str,
) {
    refresh_color(button, controller, path);
    button.connect_rgba_notify(glib::clone!(
        #[weak]
        controller,
        move |button| {
            let rgba = button.rgba();
            let color = format_color(rgba_to_color(
                rgba.red(),
                rgba.green(),
                rgba.blue(),
                rgba.alpha(),
            ));
            if controller.get_text(path) != color {
                controller.set_text(path, color);
            }
        }
    ));
}

pub fn refresh_color(button: &gtk::ColorDialogButton, controller: &SettingsController, path: &str) {
    let color = parse_color(&controller.get_text(path)).unwrap_or(0);
    let (red, green, blue, alpha) = color_to_rgba(color);
    button.set_rgba(&gtk::gdk::RGBA::new(red, green, blue, alpha));
}

/// Pick a file and store its absolute path in a text option.
pub fn choose_file(
    context: &std::rc::Rc<AppContext>,
    parent: &impl IsA<gtk::Widget>,
    path: &'static str,
    title: &str,
    patterns: &[&str],
) {
    let window = parent
        .upcast_ref::<gtk::Widget>()
        .root()
        .and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let filter = gtk::FileFilter::new();
    let filter_name = gettextrs::gettext("支持的文件");
    filter.set_name(Some(&filter_name));
    for pattern in patterns {
        filter.add_pattern(pattern);
    }
    filters.append(&filter);
    dialog.set_filters(Some(&filters));
    let context = context.clone();
    dialog.open(
        window.as_ref(),
        None::<&gio::Cancellable>,
        move |result| match result {
            Ok(file) => {
                if let Some(path_buf) = file.path() {
                    context
                        .controller
                        .set_text(path, path_buf.display().to_string());
                }
            }
            Err(error) => {
                if !error.matches(gio::IOErrorEnum::Cancelled) {
                    context.toast(format!("{}：{error}", gettextrs::gettext("无法选择文件")));
                }
            }
        },
    );
}

/// Pick a folder and store its absolute path in a text option.
pub fn choose_folder(
    context: &std::rc::Rc<AppContext>,
    parent: &impl IsA<gtk::Widget>,
    path: &'static str,
    title: &str,
) {
    let window = parent
        .upcast_ref::<gtk::Widget>()
        .root()
        .and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    let context = context.clone();
    dialog.select_folder(
        window.as_ref(),
        None::<&gio::Cancellable>,
        move |result| match result {
            Ok(file) => {
                if let Some(path_buf) = file.path() {
                    context
                        .controller
                        .set_text(path, path_buf.display().to_string());
                }
            }
            Err(error) => {
                if !error.matches(gio::IOErrorEnum::Cancelled) {
                    context.toast(format!("{}：{error}", gettextrs::gettext("无法选择目录")));
                }
            }
        },
    );
}

pub fn display_path(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        gettextrs::gettext("未设置")
    } else {
        value.to_owned()
    }
}
