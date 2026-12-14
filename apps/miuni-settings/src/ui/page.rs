//! Page registry used by the window sidebar.

use std::rc::Rc;

use adw::prelude::*;

pub trait SettingsPage {
    /// Re-read every widget from the controller. Emitted after undo, reset and
    /// reload, never on each keystroke.
    fn refresh(&self);
}

/// A page plus its sidebar metadata and a weak refresh callback.
pub struct PageHandle {
    pub id: &'static str,
    pub title: String,
    pub subtitle: String,
    pub icon: &'static str,
    pub widget: gtk::Widget,
    refresh: Rc<dyn Fn()>,
}

impl PageHandle {
    pub fn new<T>(
        id: &'static str,
        title: &str,
        subtitle: &str,
        icon: &'static str,
        page: &T,
    ) -> Self
    where
        T: SettingsPage + IsA<gtk::Widget> + glib::object::ObjectExt,
    {
        let weak = page.downgrade();
        let refresh = Rc::new(move || {
            if let Some(page) = weak.upgrade() {
                page.refresh();
            }
        });
        Self {
            id,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            icon,
            widget: page.clone().upcast::<gtk::Widget>(),
            refresh,
        }
    }

    pub fn refresh(&self) {
        (self.refresh)();
    }

    pub fn action_row(&self) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(&self.title)
            .subtitle(&self.subtitle)
            .activatable(true)
            .build();
        let image = gtk::Image::from_icon_name(self.icon);
        image.add_css_class("dim-label");
        row.add_prefix(&image);
        row.set_tooltip_text(Some(self.id));
        row
    }
}
