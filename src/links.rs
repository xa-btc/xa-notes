use eframe::egui;
use linkify::{LinkFinder, LinkKind};

fn starts_with(value: &str, prefix: &str) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
}

fn is_web_address(value: &str) -> bool {
    starts_with(value, "https://") || starts_with(value, "http://") || starts_with(value, "www.")
}

pub fn style_links(job: &mut egui::text::LayoutJob, color: egui::Color32) {
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]).url_must_have_scheme(false);
    let mut links = finder
        .links(&job.text)
        .filter(|link| is_web_address(link.as_str()))
        .peekable();
    if links.peek().is_none() {
        return;
    }

    // Keep each complete URL in one section, even when syntax highlighting splits it.
    let mut end_of_link = 0;
    for section in std::mem::take(&mut job.sections) {
        let mut start = section.byte_range.start.max(end_of_link);
        let end = section.byte_range.end;
        while let Some(link) = links.next_if(|link| link.start() < end) {
            if start < link.start() {
                job.sections.push(egui::text::LayoutSection {
                    byte_range: start..link.start(),
                    ..section.clone()
                });
            }
            let mut styled = section.clone();
            styled.byte_range = link.start()..link.end();
            styled.format.color = color;
            styled.format.underline = egui::Stroke::new(1.0_f32, color);
            job.sections.push(styled);
            end_of_link = link.end();
            start = end_of_link;
        }
        if start < end {
            job.sections.push(egui::text::LayoutSection {
                byte_range: start..end,
                ..section
            });
        }
    }
}

fn link_at(galley: &egui::Galley, pos: egui::Pos2) -> Option<&str> {
    let row = galley
        .rows
        .iter()
        .find(|r| r.rect.height() > 0. && r.rect.contains(pos))?;
    let glyph = row
        .glyphs
        .iter()
        .find(|g| g.pos.x <= pos.x && pos.x < g.max_x())?;
    let section = &galley.job.sections[glyph.section_index as usize];
    let value = &galley.job.text[section.byte_range.clone()];
    (section.format.underline.width > 0. && is_web_address(value)).then_some(value)
}

pub fn interact(ui: &egui::Ui, out: &egui::text_edit::TextEditOutput) {
    if !out.response.hovered() {
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let Some(link) = link_at(&out.galley, (pos - out.galley_pos).to_pos2()) else {
        return;
    };
    out.response
        .clone()
        .on_hover_text(format!("Ctrl+click to open {link}"));
    if ui.input(|i| i.modifiers.command) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if out.response.clicked_by(egui::PointerButton::Primary) {
            let url = if starts_with(link, "www.") {
                format!("https://{link}")
            } else {
                link.to_owned()
            };
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
}
