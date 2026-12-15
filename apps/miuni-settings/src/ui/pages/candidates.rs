//! Candidate window: page size, fonts, geometry and colours.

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
    #[template(resource = "/io/github/miuni/Settings/ui/candidates.ui")]
    pub struct CandidatesPage {
        #[template_child]
        pub page_size_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub font_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_font_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub japanese_font_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub clear_japanese_font_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub theme_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub char_width_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub line_height_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub max_width_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub padding_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub corner_radius_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub background_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub background_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub clear_background_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub border_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub border_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub clear_border_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub selected_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub selected_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub clear_selected_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub text_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub text_color: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub clear_text_button: TemplateChild<gtk::Button>,
        pub controller: RefCell<Option<SettingsController>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CandidatesPage {
        const NAME: &'static str = "MiuniCandidatesPage";
        type Type = super::CandidatesPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(object: &glib::subclass::InitializingObject<Self>) {
            object.init_template();
        }
    }

    impl adw::subclass::prelude::PreferencesPageImpl for CandidatesPage {}

    impl ObjectImpl for CandidatesPage {}
    impl WidgetImpl for CandidatesPage {}
}

glib::wrapper! {
    pub struct CandidatesPage(ObjectSubclass<imp::CandidatesPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl CandidatesPage {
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
            .expect("candidates controller")
    }

    fn setup(&self, context: &Rc<AppContext>) {
        let controller = context.controller.clone();
        self.imp().controller.replace(Some(controller.clone()));
        let imp = self.imp();

        row::bind_spin(&imp.page_size_row, &controller, "candidates.page_size");
        row::bind_combo(&imp.theme_row, &controller, "popup.theme", theme_options());
        row::bind_spin(&imp.char_width_row, &controller, "popup.char_width");
        row::bind_spin(&imp.line_height_row, &controller, "popup.line_height");
        row::bind_spin(&imp.max_width_row, &controller, "popup.max_width");
        row::bind_spin(&imp.padding_row, &controller, "popup.padding");
        row::bind_spin(&imp.corner_radius_row, &controller, "popup.corner_radius");

        for (row, clear, path, label) in [
            (
                &imp.font_row,
                &imp.clear_font_button,
                "candidates.font",
                gettext("恢复默认 MiSans Medium"),
            ),
            (
                &imp.japanese_font_row,
                &imp.clear_japanese_font_button,
                "candidates.japanese_font",
                gettext("恢复默认 Noto Sans CJK JP"),
            ),
        ] {
            labels::apply_row(&**row, path);
            row.connect_activated(glib::clone!(
                #[strong]
                context,
                #[weak(rename_to = page)]
                self,
                move |_| {
                    row::choose_file(
                        &context,
                        &page,
                        path,
                        &gettext("选择字体"),
                        &["*.ttf", "*.otf", "*.ttc", "*.otc"],
                    );
                }
            ));
            clear.set_tooltip_text(Some(&label));
            clear.connect_clicked(glib::clone!(
                #[weak]
                controller,
                move |_| {
                    controller.set_text(path, "");
                }
            ));
        }

        for (row, clear, button, path) in [
            (
                &imp.background_row,
                &imp.clear_background_button,
                &imp.background_color,
                "popup.background",
            ),
            (
                &imp.border_row,
                &imp.clear_border_button,
                &imp.border_color,
                "popup.border",
            ),
            (
                &imp.selected_row,
                &imp.clear_selected_button,
                &imp.selected_color,
                "popup.selected",
            ),
            (
                &imp.text_row,
                &imp.clear_text_button,
                &imp.text_color,
                "popup.text",
            ),
        ] {
            labels::apply_row(&**row, path);
            button.update_property(&[gtk::accessible::Property::Label(&labels::option_title(
                path,
            ))]);
            row::bind_color(button, &controller, path);
            clear.connect_clicked(glib::clone!(
                #[weak]
                controller,
                move |_| {
                    controller.set_text(path, "0x00000000");
                }
            ));
        }

        self.refresh();
    }
}

impl SettingsPage for CandidatesPage {
    fn refresh(&self) {
        let controller = self.controller();
        let imp = self.imp();
        row::refresh_spin(&imp.page_size_row, &controller, "candidates.page_size");
        row::refresh_combo(&imp.theme_row, &controller, "popup.theme", &theme_options());
        row::refresh_spin(&imp.char_width_row, &controller, "popup.char_width");
        row::refresh_spin(&imp.line_height_row, &controller, "popup.line_height");
        row::refresh_spin(&imp.max_width_row, &controller, "popup.max_width");
        row::refresh_spin(&imp.padding_row, &controller, "popup.padding");
        row::refresh_spin(&imp.corner_radius_row, &controller, "popup.corner_radius");

        let font = controller.get_text("candidates.font");
        imp.font_row.set_subtitle(&if font.trim().is_empty() {
            gettext("随应用安装的 MiSans Medium（默认）")
        } else {
            row::display_path(&font)
        });
        imp.clear_font_button.set_sensitive(!font.trim().is_empty());
        let japanese_font = controller.get_text("candidates.japanese_font");
        imp.japanese_font_row
            .set_subtitle(&if japanese_font.trim().is_empty() {
                gettext("随应用安装的 Noto Sans CJK JP（默认）")
            } else {
                row::display_path(&japanese_font)
            });
        imp.clear_japanese_font_button
            .set_sensitive(!japanese_font.trim().is_empty());

        for (row, clear, button, path) in [
            (
                &imp.background_row,
                &imp.clear_background_button,
                &imp.background_color,
                "popup.background",
            ),
            (
                &imp.border_row,
                &imp.clear_border_button,
                &imp.border_color,
                "popup.border",
            ),
            (
                &imp.selected_row,
                &imp.clear_selected_button,
                &imp.selected_color,
                "popup.selected",
            ),
            (
                &imp.text_row,
                &imp.clear_text_button,
                &imp.text_color,
                "popup.text",
            ),
        ] {
            row::refresh_color(button, &controller, path);
            let automatic = controller.get_text(path) == "0x00000000";
            row.set_subtitle(&if automatic {
                gettext("自动：跟随 Material 3 主题")
            } else {
                gettext("自定义颜色，覆盖主题")
            });
            clear.set_sensitive(!automatic);
        }
    }
}

/// Popup appearance choices, in combo-row order.
fn theme_options() -> Vec<(&'static str, String)> {
    vec![
        ("auto", gettext("跟随系统")),
        ("light", gettext("浅色")),
        ("dark", gettext("深色")),
    ]
}
