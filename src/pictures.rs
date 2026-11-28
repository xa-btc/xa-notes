use base64::prelude::*;
use eframe::egui;
use image::{ImageEncoder, codecs::png::PngEncoder};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

static PASTE_SHORTCUT: AtomicBool = AtomicBool::new(false);

// egui-winit consumes Ctrl+V and emits no paste event for bitmap-only clipboards.
#[cfg(windows)]
pub fn paste_hook() -> eframe::EventLoopBuilderHook {
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL},
        WindowsAndMessaging::{MSG, WM_KEYDOWN},
    };
    use winit::platform::windows::EventLoopBuilderExtWindows;
    Box::new(|builder| {
        builder.with_msg_hook(|ptr| {
            // winit supplies the current MSG for the duration of this callback.
            let msg = unsafe { &*ptr.cast::<MSG>() };
            if msg.message == WM_KEYDOWN
                && msg.wParam == usize::from(b'V')
                && unsafe { GetKeyState(i32::from(VK_CONTROL)) } < 0
            {
                PASTE_SHORTCUT.store(true, Ordering::Relaxed);
            }
            false
        });
    })
}

pub fn take_paste_shortcut() -> bool {
    PASTE_SHORTCUT.swap(false, Ordering::Relaxed)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Picture {
    png: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    placement: Option<Placement>,
    #[serde(skip)]
    texture: Option<Result<egui::TextureHandle, String>>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Placement {
    x: f32,
    y: f32,
    width: f32,
}

impl Picture {
    fn encode(image: arboard::ImageData<'_>) -> Result<Self, String> {
        let width = u32::try_from(image.width).map_err(|e| e.to_string())?;
        let height = u32::try_from(image.height).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(&image.bytes, width, height, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            png: BASE64_STANDARD.encode(bytes),
            placement: None,
            texture: None,
        })
    }

    fn load(&self, ctx: &egui::Context) -> Result<egui::TextureHandle, String> {
        let bytes = BASE64_STANDARD
            .decode(&self.png)
            .map_err(|e| e.to_string())?;
        let rgba = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let limit = ctx.input(|i| i.max_texture_side) as u32;
        let rgba = if rgba.width().max(rgba.height()) > limit {
            rgba.thumbnail(limit, limit)
        } else {
            rgba
        }
        .into_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            &rgba,
        );
        Ok(ctx.load_texture("page image", pixels, egui::TextureOptions::LINEAR))
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        origin: egui::Pos2,
        initial: egui::Vec2,
        viewport_width: f32,
    ) -> (egui::Rect, bool, bool) {
        if self.texture.is_none() {
            self.texture = Some(self.load(ui.ctx()));
        }
        let texture = self.texture.as_ref().unwrap();
        let native = texture
            .as_ref()
            .map_or(egui::vec2(140., 34.), |t| t.size_vec2());
        let mut changed = self.placement.is_none();
        let placement = self.placement.get_or_insert_with(|| Placement {
            x: initial.x.max(0.),
            y: initial.y.max(0.),
            width: native.x.min(viewport_width.max(32.)),
        });
        let aspect = native.y / native.x;
        let rect_for = |place: &Placement| {
            egui::Rect::from_min_size(
                origin + egui::vec2(place.x, place.y),
                egui::vec2(place.width, place.width * aspect),
            )
        };
        let rect = rect_for(placement);
        let image = ui
            .interact(rect, id, egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        let handle_for = |rect: egui::Rect| {
            if rect.width().min(rect.height()) < 24. {
                egui::Rect::from_min_size(rect.max, egui::vec2(10., 10.))
            } else {
                egui::Rect::from_min_max(rect.max - egui::vec2(14., 14.), rect.max)
            }
        };
        let handle = ui
            .interact(handle_for(rect), id.with("resize"), egui::Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        let drag = if handle.dragged() { &handle } else { &image };
        if drag.dragged()
            && let Some(pos) = drag.interact_pointer_pos()
        {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let corner = if handle.dragged() { rect.max } else { rect.min };
            let offset_id = drag.id.with("grab offset");
            if drag.drag_started() {
                ui.data_mut(|d| d.insert_temp(offset_id, corner - start));
            }
            let offset = ui
                .data(|d| d.get_temp::<egui::Vec2>(offset_id))
                .unwrap_or_default();
            let target = pos + offset;
            if handle.dragged() {
                let size = target - rect.min;
                placement.width = ((size.x + aspect * size.y) / (1. + aspect * aspect)).max(16.);
            } else {
                placement.x = (target.x - origin.x).max(0.);
                placement.y = (target.y - origin.y).max(0.);
            }
            changed = true;
        }
        let rect = rect_for(placement);
        match texture {
            Ok(t) => egui::Image::new(t).paint_at(ui, rect),
            Err(error) => {
                ui.painter().text(
                    rect.min,
                    egui::Align2::LEFT_TOP,
                    format!("Image unavailable: {error}"),
                    egui::FontId::default(),
                    ui.visuals().error_fg_color,
                );
            }
        }
        if image.hovered() || handle.hovered() || image.dragged() || handle.dragged() {
            let color = ui.visuals().hyperlink_color;
            ui.painter().rect_stroke(
                rect,
                0.,
                egui::Stroke::new(1.0_f32, color),
                egui::StrokeKind::Inside,
            );
            ui.painter().rect_filled(handle_for(rect), 2., color);
        }
        let mut remove = false;
        image.context_menu(|ui| {
            if ui.button("Remove image").clicked() {
                remove = true;
                ui.close_menu();
            }
        });
        (rect.union(handle_for(rect)), changed, remove)
    }
}

// Coordinates are relative to the galley so scrolling moves text and pictures together.
pub fn canvas(
    ui: &mut egui::Ui,
    images: &mut Vec<Picture>,
    out: &egui::text_edit::TextEditOutput,
    before_paste: usize,
    width: f32,
) -> bool {
    let origin = out.galley_pos;
    let caret = out
        .state
        .cursor
        .char_range()
        .map(|r| out.galley.pos_from_ccursor(r.primary).min.to_vec2())
        .unwrap_or_default();
    let mut legacy_y = out.galley.size().y + ui.spacing().item_spacing.y;
    let mut changed = false;
    let mut remove = None;
    for (i, picture) in images.iter_mut().enumerate() {
        let initial = if i >= before_paste {
            caret
        } else {
            egui::vec2(0., legacy_y)
        };
        let (rect, updated, deleted) = picture.show(
            ui,
            out.response.id.with(("picture", i)),
            origin,
            initial,
            width,
        );
        legacy_y = legacy_y.max(rect.bottom() - origin.y + ui.spacing().item_spacing.y);
        ui.expand_to_include_rect(rect);
        changed |= updated;
        if deleted {
            remove = Some(i);
        }
    }
    if let Some(i) = remove {
        images.remove(i);
        changed = true;
    }
    changed
}

// Return false for a text clipboard so the normal editor paste can proceed.
pub fn paste(images: &mut Vec<Picture>, notice: &mut String) -> bool {
    let result = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_image());
    match result {
        Ok(bitmap) => match Picture::encode(bitmap) {
            Ok(picture) => images.push(picture),
            Err(e) => *notice = format!("Could not store clipboard image: {e}"),
        },
        Err(arboard::Error::ContentNotAvailable) => return false,
        Err(e) => {
            *notice = format!("Could not read clipboard image: {e}");
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Store;

    #[test]
    fn canvas_paste_at_caret_then_drag_resize_and_reopen() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("text");
        let text = "first line\nsecond line\nthird line";
        let mut body = text.to_owned();
        let mut pictures = Vec::new();
        let cursor = egui::text::CCursor::new(14);
        let frame = |events, body: &mut String, images: &mut Vec<Picture>, prior| {
            let mut anchor = egui::Pos2::ZERO;
            let mut origin = egui::Pos2::ZERO;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = egui::TextEdit::multiline(body)
                            .id(id)
                            .desired_width(400.)
                            .show(ui);
                        origin = out.galley_pos;
                        anchor = out.galley.pos_from_ccursor(cursor).min;
                        canvas(ui, images, &out, prior, 400.);
                    });
                },
            );
            (origin, anchor)
        };
        frame(vec![], &mut body, &mut pictures, 0);
        let mut state = egui::TextEdit::load_state(&ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
        state.store(&ctx, id);
        pictures.push(
            Picture::encode(arboard::ImageData {
                width: 80,
                height: 40,
                bytes: vec![255; 80 * 40 * 4].into(),
            })
            .unwrap(),
        );
        let (origin, anchor) = frame(vec![], &mut body, &mut pictures, 0);
        let placed = pictures[0].placement.unwrap();
        assert_eq!(egui::pos2(placed.x, placed.y), anchor);
        assert!(anchor.y > 0. && anchor.x > 0.);
        let drag =
            |from: egui::Pos2, delta: egui::Vec2, body: &mut String, images: &mut Vec<Picture>| {
                let to = from + delta;
                let button = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(
                    vec![egui::Event::PointerMoved(from), button(from, true)],
                    body,
                    images,
                    1,
                );
                frame(vec![egui::Event::PointerMoved(to)], body, images, 1);
                frame(vec![button(to, false)], body, images, 1);
            };
        let delta = egui::vec2(40., 60.);
        drag(
            origin + anchor.to_vec2() + egui::vec2(20., 10.),
            delta,
            &mut body,
            &mut pictures,
        );
        let moved = pictures[0].placement.unwrap();
        assert_eq!(egui::pos2(moved.x, moved.y), anchor + delta);
        drag(
            origin + egui::vec2(moved.x + 77., moved.y + 37.),
            egui::vec2(20., 10.),
            &mut body,
            &mut pictures,
        );
        let restored: Vec<Picture> =
            serde_json::from_slice(&serde_json::to_vec(&pictures).unwrap()).unwrap();
        let actual = restored[0].placement.unwrap();
        assert_eq!((actual.x, actual.y, actual.width), (moved.x, moved.y, 100.));
        let (_, after) = frame(vec![], &mut body, &mut pictures, 1);
        assert_eq!(after, anchor);
        assert_eq!(body, text);
    }

    #[test]
    fn pasted_bitmap_survives_save_and_can_render_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(dir.path().into()).unwrap();
        let pixels = [255, 0, 0, 255, 0, 128, 0, 127];
        let picture = Picture::encode(arboard::ImageData {
            width: 2,
            height: 1,
            bytes: pixels.as_slice().into(),
        })
        .unwrap();
        library.books[0].sections[0].pages[0].images.push(picture);
        store.save(&library).unwrap();
        drop(store);
        let (_, mut library) = Store::open(dir.path().into()).unwrap();
        let picture = &mut library.books[0].sections[0].pages[0].images[0];
        let png = BASE64_STANDARD.decode(&picture.png).unwrap();
        assert_eq!(
            image::load_from_memory(&png).unwrap().into_rgba8().as_raw(),
            &pixels
        );
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                picture.show(
                    ui,
                    egui::Id::new("image"),
                    ui.min_rect().min,
                    egui::Vec2::ZERO,
                    200.0,
                );
            });
        });
        assert_eq!(
            picture.texture.as_ref().unwrap().as_ref().unwrap().size(),
            [2, 1]
        );
    }
}
