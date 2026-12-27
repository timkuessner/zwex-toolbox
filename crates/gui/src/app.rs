use eframe::egui;

use crate::tools::Tools;
use crate::ui::toolbar::Tab;
use crate::ui::{background, dialog, header, tool_list, toolbar};

#[derive(Default)]
pub struct App {
    tab: Tab,
    tools: Tools,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let focused = ui.input(|input| input.focused);
        self.tools.update(ui.ctx(), focused);

        background::paint(ui.painter(), ui.max_rect());
        header::show(ui);
        toolbar::show(ui, &mut self.tab, &mut self.tools);
        tool_list::show(ui, &mut self.tools);
        dialog::show(ui.ctx(), &mut self.tools);
    }
}
