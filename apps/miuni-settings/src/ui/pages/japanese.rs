//! Japanese input: romaji standard, katakana, kyūjitai and dictionary.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::labels;
use crate::ui::page::SettingsPage;
use crate::ui::row;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/japanese.ui")]
    pub struct JapanesePage {
        #[template_child]
        pub romaji_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub katakana_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub kyujitai_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub ja_dictionary_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_ja_dictionary_button: TemplateChild<gtk::Button>,
        pub controller: RefCell<Option<SettingsController>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for JapanesePage {
        const NAME: &'static str = "MiuniJapanesePage";
        type Type = super::JapanesePage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for JapanesePage {}

    impl ObjectImpl for JapanesePage {}
    impl WidgetImpl for JapanesePage {}
}

glib::wrapper! {
    pub struct JapanesePage(ObjectSubclass<imp::JapanesePage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl JapanesePage {
    pub fn new(context: &Rc<AppContext>) -> Self {
        let page: Self = glib::Object::builder().build();
        page.setup(context);
        page
    }

    fn controller(&self) -> SettingsController {
        self.imp()
            .controller
            .borrow()
            .clone()
            .expect("japanese controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        row::bind_combo(
            &self.imp().romaji_row,
            &controller,
            "ja.romaji.standard",
            vec![
                ("hepburn", labels::romaji_name("hepburn")),
                ("kunrei", labels::romaji_name("kunrei")),
                ("nihon", labels::romaji_name("nihon")),
            ],
        );
        row::bind_switch(
            &self.imp().katakana_row,
            &controller,
            "ja.katakana_on_shift",
        );
        row::bind_switch(&self.imp().kyujitai_row, &controller, "ja.kyujitai");

        labels::apply_row(&*self.imp().ja_dictionary_row, "ja.dictionary");
        self.imp().ja_dictionary_row.connect_activated(glib::clone!(
            #[strong]
            context,
            #[weak(rename_to = page)]
            self,
            move |_| {
                row::choose_file(
                    &context,
                    &page,
                    "ja.dictionary",
                    &gettext("选择日语词典"),
                    &["*.tsv", "*.txt"],
                );
            }
        ));
        self.imp()
            .clear_ja_dictionary_button
            .connect_clicked(glib::clone!(
                #[weak]
                controller,
                move |_| {
                    controller.set_text("ja.dictionary", "");
                }
            ));

        self.refresh();
    }
}

impl SettingsPage for JapanesePage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        row::refresh_combo(
            &imp.romaji_row,
            &controller,
            "ja.romaji.standard",
            &[
                ("hepburn", labels::romaji_name("hepburn")),
                ("kunrei", labels::romaji_name("kunrei")),
                ("nihon", labels::romaji_name("nihon")),
            ],
        );
        row::refresh_switch(&imp.katakana_row, &controller, "ja.katakana_on_shift");
        row::refresh_switch(&imp.kyujitai_row, &controller, "ja.kyujitai");
        let dictionary = controller.get_text("ja.dictionary");
        let subtitle = if dictionary.trim().is_empty() {
            gettext("随应用安装的全量 Mozc 词典")
        } else {
            row::display_path(&dictionary)
        };
        imp.ja_dictionary_row.set_subtitle(&subtitle);
        imp.clear_ja_dictionary_button
            .set_sensitive(!dictionary.trim().is_empty());
    }
}
