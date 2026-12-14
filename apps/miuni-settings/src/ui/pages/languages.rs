//! Languages: slots, assembly and switch bindings.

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

const LANGUAGES: &[&str] = &["zh", "ja", "en", "ko"];

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/languages.ui")]
    pub struct LanguagesPage {
        #[template_child]
        pub slot_0: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub slot_1: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub slot_2: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub shift_tap_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub assembly_mode_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub members_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub bindings_row: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub add_binding_button: TemplateChild<gtk::Button>,
        pub controller: RefCell<Option<SettingsController>>,
        pub binding_rows: RefCell<Vec<adw::ActionRow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LanguagesPage {
        const NAME: &'static str = "MiuniLanguagesPage";
        type Type = super::LanguagesPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for LanguagesPage {}

    impl ObjectImpl for LanguagesPage {}
    impl WidgetImpl for LanguagesPage {}
}

glib::wrapper! {
    pub struct LanguagesPage(ObjectSubclass<imp::LanguagesPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl LanguagesPage {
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
            .expect("languages controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));

        for (index, row) in [&self.imp().slot_0, &self.imp().slot_1, &self.imp().slot_2]
            .into_iter()
            .enumerate()
        {
            let names: Vec<String> = LANGUAGES
                .iter()
                .map(|code| labels::language_name(code))
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            row.set_model(Some(&gtk::StringList::new(&names)));
            row.set_subtitle(&format!("{} {}", gettext("槽位"), index + 1));
            row.connect_selected_notify(glib::clone!(
                #[weak]
                controller,
                move |row| {
                    let mut slots = controller.get_list("slots.languages");
                    if slots.len() != 3 {
                        return;
                    }
                    let selected = row.selected() as usize;
                    if let Some(code) = LANGUAGES.get(selected) {
                        if slots.get(index).map(String::as_str) != Some(*code) {
                            slots[index] = (*code).to_owned();
                            controller.set_list("slots.languages", slots);
                        }
                    }
                }
            ));
        }

        row::bind_combo(
            &self.imp().shift_tap_row,
            &controller,
            "slots.shift_tap",
            vec![
                ("forward", labels::shift_tap_name("forward")),
                ("swallow", labels::shift_tap_name("swallow")),
            ],
        );
        row::bind_combo(
            &self.imp().assembly_mode_row,
            &controller,
            "assembly.mode",
            vec![
                ("slots", labels::assembly_mode_name("slots")),
                ("mixed", labels::assembly_mode_name("mixed")),
            ],
        );

        labels::apply_row(&*self.imp().members_row, "assembly.members");
        self.imp().members_row.connect_apply(glib::clone!(
            #[weak]
            controller,
            #[weak(rename_to = page)]
            self,
            move |row| {
                let members: Vec<String> = row
                    .text()
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect();
                if controller.get_list("assembly.members") != members {
                    controller.set_list("assembly.members", members);
                    page.refresh();
                }
            }
        ));

        self.imp().add_binding_button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.add_binding()
        ));

        self.reload_bindings();
        self.refresh();
    }

    fn reload_bindings(&self) {
        let imp = self.imp();
        for row in imp.binding_rows.borrow_mut().drain(..) {
            imp.bindings_row.remove(&row);
        }
        let bindings = self.controller().get_list("slots.bindings");
        imp.bindings_row
            .set_subtitle(&format!("{} {}", bindings.len(), gettext("条绑定")));
        for binding in bindings {
            let row = adw::ActionRow::builder()
                .title(&binding)
                .subtitle(gettext("trigger=action"))
                .build();
            let delete = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .valign(gtk::Align::Center)
                .tooltip_text(gettext("删除这条绑定"))
                .css_classes(["flat"])
                .build();
            delete.update_property(&[gtk::accessible::Property::Label(&gettext("删除绑定"))]);
            delete.connect_clicked(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.delete_binding(&binding)
            ));
            row.add_suffix(&delete);
            imp.bindings_row.add_row(&row);
            imp.binding_rows.borrow_mut().push(row);
        }
    }

    fn delete_binding(&self, binding: &str) {
        let controller = self.controller();
        let mut bindings = controller.get_list("slots.bindings");
        bindings.retain(|item| item != binding);
        if bindings.is_empty() {
            controller.toast(gettext("至少保留一条切换绑定"), false);
            return;
        }
        if controller.set_list("slots.bindings", bindings) {
            self.reload_bindings();
            self.controller()
                .toast(format!("{} {}", gettext("已删除"), binding), true);
        }
    }

    fn add_binding(&self) {
        let entry = gtk::Entry::builder()
            .placeholder_text(gettext("例如 ctrl+space=toggle:0,2"))
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("添加切换绑定"))
            .body(gettext(
                "格式为 trigger=action。shift-tap=cycle 可单独使用。",
            ))
            .extra_child(&entry)
            .build();
        dialog.add_response("cancel", &gettext("取消"));
        dialog.add_response("add", &gettext("添加"));
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, response| {
                    if response != "add" {
                        return;
                    }
                    let text = entry.text().to_string();
                    let text = text.trim();
                    if text.is_empty() {
                        return;
                    }
                    let controller = page.controller();
                    let mut bindings = controller.get_list("slots.bindings");
                    if bindings.iter().any(|item| item == text) {
                        controller.toast(gettext("这条绑定已经存在"), false);
                        return;
                    }
                    bindings.push(text.to_owned());
                    if controller.set_list("slots.bindings", bindings) {
                        page.reload_bindings();
                        controller.toast(gettext("已添加绑定"), false);
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }
}

impl SettingsPage for LanguagesPage {
    fn refresh(&self) {
        let controller = self.controller();
        let slots = controller.get_list("slots.languages");
        let rows = [&self.imp().slot_0, &self.imp().slot_1, &self.imp().slot_2];
        for (index, row) in rows.into_iter().enumerate() {
            let position = slots
                .get(index)
                .and_then(|code| LANGUAGES.iter().position(|item| item == code))
                .unwrap_or(0) as u32;
            if row.selected() != position {
                row.set_selected(position);
            }
        }
        row::refresh_combo(
            &self.imp().shift_tap_row,
            &controller,
            "slots.shift_tap",
            &[
                ("forward", labels::shift_tap_name("forward")),
                ("swallow", labels::shift_tap_name("swallow")),
            ],
        );
        row::refresh_combo(
            &self.imp().assembly_mode_row,
            &controller,
            "assembly.mode",
            &[
                ("slots", labels::assembly_mode_name("slots")),
                ("mixed", labels::assembly_mode_name("mixed")),
            ],
        );
        let mixed = controller.get_text("assembly.mode") == "mixed";
        self.imp().members_row.set_sensitive(mixed);
        let members = controller.get_list("assembly.members").join(", ");
        if self.imp().members_row.text() != members {
            self.imp().members_row.set_text(&members);
        }
        self.reload_bindings();
    }
}
