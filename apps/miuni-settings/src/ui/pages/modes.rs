//! U and V temporary input modes.

use std::cell::RefCell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::glib;

use crate::ui::controller::{AppContext, SettingsController};
use crate::ui::page::SettingsPage;
use crate::ui::row;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/miuni/Settings/ui/modes.ui")]
    pub struct ModesPage {
        #[template_child]
        pub u_enabled_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub u_trigger_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub u_cjk_only_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub v_enabled_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub v_trigger_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub v_symbols_row: TemplateChild<adw::SwitchRow>,
        pub controller: RefCell<Option<SettingsController>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ModesPage {
        const NAME: &'static str = "MiuniModesPage";
        type Type = super::ModesPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for ModesPage {}

    impl ObjectImpl for ModesPage {}
    impl WidgetImpl for ModesPage {}
}

glib::wrapper! {
    pub struct ModesPage(ObjectSubclass<imp::ModesPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ModesPage {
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
            .expect("modes controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        let imp = self.imp();
        row::bind_switch(&imp.u_enabled_row, &controller, "modes.u.enabled");
        row::bind_entry(&imp.u_trigger_row, &controller, "modes.u.trigger");
        row::bind_switch(&imp.u_cjk_only_row, &controller, "modes.u.cjk_only");
        row::bind_switch(&imp.v_enabled_row, &controller, "modes.v.enabled");
        row::bind_entry(&imp.v_trigger_row, &controller, "modes.v.trigger");
        row::bind_switch(&imp.v_symbols_row, &controller, "modes.v.symbols");
        self.refresh();
    }
}

impl SettingsPage for ModesPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        row::refresh_switch(&imp.u_enabled_row, &controller, "modes.u.enabled");
        row::refresh_entry(&imp.u_trigger_row, &controller, "modes.u.trigger");
        row::refresh_switch(&imp.u_cjk_only_row, &controller, "modes.u.cjk_only");
        row::refresh_switch(&imp.v_enabled_row, &controller, "modes.v.enabled");
        row::refresh_entry(&imp.v_trigger_row, &controller, "modes.v.trigger");
        row::refresh_switch(&imp.v_symbols_row, &controller, "modes.v.symbols");
    }
}
