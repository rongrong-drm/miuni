//! Chinese input: schemes, double pinyin and dictionaries.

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
    #[template(resource = "/io/github/miuni/Settings/ui/chinese.ui")]
    pub struct ChinesePage {
        #[template_child]
        pub pinyin_switch: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub wubi_switch: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub traditional_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub double_pinyin_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub double_pinyin_scheme_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub dictionary_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_dictionary_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub wubi_version_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub wubi_table_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_table_button: TemplateChild<gtk::Button>,
        pub controller: RefCell<Option<SettingsController>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChinesePage {
        const NAME: &'static str = "MiuniChinesePage";
        type Type = super::ChinesePage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for ChinesePage {}

    impl ObjectImpl for ChinesePage {}
    impl WidgetImpl for ChinesePage {}
}

glib::wrapper! {
    pub struct ChinesePage(ObjectSubclass<imp::ChinesePage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ChinesePage {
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
            .expect("chinese controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));

        row::bind_switch(&self.imp().traditional_row, &controller, "zh.traditional");
        row::bind_switch(
            &self.imp().double_pinyin_row,
            &controller,
            "zh.pinyin.double_pinyin",
        );
        row::bind_combo(
            &self.imp().double_pinyin_scheme_row,
            &controller,
            "zh.pinyin.double_pinyin_scheme",
            vec![("ziranma", labels::double_pinyin_name("ziranma"))],
        );
        row::bind_combo(
            &self.imp().wubi_version_row,
            &controller,
            "zh.wubi.version",
            vec![("98", labels::wubi_version_name("98"))],
        );

        for (row, scheme) in [
            (&self.imp().pinyin_switch, "pinyin"),
            (&self.imp().wubi_switch, "wubi"),
        ] {
            row.set_subtitle(&gettext("参与同一段组字；至少启用一种"));
            row.connect_active_notify(glib::clone!(
                #[weak]
                controller,
                #[weak(rename_to = page)]
                self,
                move |row| {
                    let mut schemes = controller.get_list("zh.schemes");
                    let enabled = schemes.iter().any(|item| item == scheme);
                    if row.is_active() && !enabled {
                        schemes.push(scheme.to_owned());
                    } else if !row.is_active() && enabled {
                        schemes.retain(|item| item != scheme);
                    } else {
                        return;
                    }
                    if schemes.is_empty() {
                        controller.toast(gettext("至少启用一种中文方案"), false);
                        page.refresh();
                        return;
                    }
                    if !controller.set_list("zh.schemes", schemes) {
                        page.refresh();
                    }
                }
            ));
        }

        labels::apply_row(&*self.imp().dictionary_row, "zh.pinyin.dictionary");
        self.imp().dictionary_row.connect_activated(glib::clone!(
            #[strong]
            context,
            #[weak(rename_to = page)]
            self,
            move |_| {
                row::choose_file(
                    &context,
                    &page,
                    "zh.pinyin.dictionary",
                    &gettext("选择拼音词库"),
                    &["*.tsv", "*.txt", "*.yaml"],
                );
            }
        ));
        self.imp()
            .clear_dictionary_button
            .connect_clicked(glib::clone!(
                #[weak]
                controller,
                move |_| {
                    controller.set_text("zh.pinyin.dictionary", "");
                }
            ));

        labels::apply_row(&*self.imp().wubi_table_row, "zh.wubi.table");
        self.imp().wubi_table_row.connect_activated(glib::clone!(
            #[strong]
            context,
            #[weak(rename_to = page)]
            self,
            move |_| {
                row::choose_file(
                    &context,
                    &page,
                    "zh.wubi.table",
                    &gettext("选择五笔码表"),
                    &["*.tsv", "*.txt"],
                );
            }
        ));
        self.imp().clear_table_button.connect_clicked(glib::clone!(
            #[weak]
            controller,
            move |_| {
                controller.set_text("zh.wubi.table", "");
            }
        ));

        self.refresh();
    }
}

impl SettingsPage for ChinesePage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        let schemes = controller.get_list("zh.schemes");
        imp.pinyin_switch
            .set_active(schemes.iter().any(|item| item == "pinyin"));
        imp.wubi_switch
            .set_active(schemes.iter().any(|item| item == "wubi"));
        row::refresh_switch(&imp.traditional_row, &controller, "zh.traditional");
        row::refresh_switch(
            &imp.double_pinyin_row,
            &controller,
            "zh.pinyin.double_pinyin",
        );
        row::refresh_combo(
            &imp.double_pinyin_scheme_row,
            &controller,
            "zh.pinyin.double_pinyin_scheme",
            &[("ziranma", labels::double_pinyin_name("ziranma"))],
        );
        row::refresh_combo(
            &imp.wubi_version_row,
            &controller,
            "zh.wubi.version",
            &[("98", labels::wubi_version_name("98"))],
        );
        let dictionary = controller.get_text("zh.pinyin.dictionary");
        let subtitle = if dictionary.trim().is_empty() {
            gettext("随应用安装的 MIT + 万象拼音词库")
        } else {
            row::display_path(&dictionary)
        };
        imp.dictionary_row.set_subtitle(&subtitle);
        imp.clear_dictionary_button
            .set_sensitive(!dictionary.trim().is_empty());
        let table = controller.get_text("zh.wubi.table");
        let table_subtitle = if table.trim().is_empty() {
            gettext("随应用安装的水杉 98 五笔词库")
        } else {
            row::display_path(&table)
        };
        imp.wubi_table_row.set_subtitle(&table_subtitle);
        imp.clear_table_button
            .set_sensitive(!table.trim().is_empty());
    }
}
