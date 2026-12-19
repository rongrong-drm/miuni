//! ListView row for one personal dictionary.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use crate::ui::labels;
use miuni_settings_core::dictionaries::DictInfo;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/dict-row.ui")]
    pub struct DictRow {
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub enabled_label: TemplateChild<gtk::Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DictRow {
        const NAME: &'static str = "MiuniDictRow";
        type Type = super::DictRow;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl BoxImpl for DictRow {}
    impl ObjectImpl for DictRow {}
    impl WidgetImpl for DictRow {}
}

glib::wrapper! {
    pub struct DictRow(ObjectSubclass<imp::DictRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl DictRow {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn bind(&self, info: &DictInfo) {
        self.imp().title_label.set_text(&info.name);
        let mut subtitle = format!(
            "{} · {} {}",
            labels::language_name(&info.language),
            info.entry_count,
            gettext("条")
        );
        if info.priority != 0 {
            subtitle.push_str(&format!(" · P{}", info.priority));
        }
        self.imp().subtitle_label.set_text(&subtitle);
        self.set_tooltip_text(Some(&info.dir.display().to_string()));
        self.imp()
            .enabled_label
            .set_text(&gettext(if info.enabled { "启用" } else { "停用" }));
        self.set_opacity(if info.enabled { 1.0 } else { 0.6 });
    }
}

impl Default for DictRow {
    fn default() -> Self {
        Self::new()
    }
}
