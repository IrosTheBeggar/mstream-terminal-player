//! A cover drawn by egui in the GUI's own window, in any slot of any of its
//! faces: the bar card's recipe, for whoever has a slot and a picture.

use egui::epaint::StrokeKind;
use egui::{Id, Stroke, Ui, vec2};

use crate::gui::window::studio::{self, Pal};
use crate::tui::art::Art;

/// `art` in `slot`: the picture as a texture under `id`, made once for each
/// picture at the size the slot draws it (`studio::halvings`, as the
/// window's other pictures are fitted down) and drawn whole with corners of
/// `radius`; until it is decoded, or with none, the empty slot, a hairline
/// in the strong edge. egui keeps a texture under each id for good and lets
/// it go only for the next picture under the same one (`studio::texture`),
/// so a list hands in its slots' ids, never its items'. Returns where it
/// drew.
pub(crate) fn picture(ui: &Ui, id: Id, slot: egui::Rect, art: Option<&Art>, radius: u8, pal: &Pal) -> egui::Rect {
    let picture = art.and_then(|art| {
        let crisp = art.is_crisp();
        let size = vec2(art.width() as f32, art.height() as f32);
        let halvings = if crisp { 0 } else { studio::halvings(size, slot, ui.ctx().pixels_per_point()) };
        studio::texture(ui.ctx(), id.with(halvings), art.id(), crisp, || {
            let mut image = egui::ColorImage::from_rgb([art.width() as usize, art.height() as usize], art.rgb());
            for _ in 0..halvings {
                image = studio::halved(&image);
            }
            Some(image)
        })
    });
    match picture {
        Some(texture) => studio::picture_in(ui, slot, &texture, radius),
        None => {
            ui.painter().rect_stroke(slot, studio::square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
            slot
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::{CornerRadius, Shape};
    use egui::{Pos2, TextureId, pos2};

    use super::*;

    /// A list's slot `k`: 40 points square, 48 from the one above.
    fn slot(k: usize) -> egui::Rect {
        egui::Rect::from_min_size(pos2(4.0, 4.0 + 48.0 * k as f32), vec2(40.0, 40.0))
    }

    fn cover(shade: u8) -> Art {
        Art::from_rgb(128, 128, vec![shade; 128 * 128 * 3]).expect("a picture")
    }

    /// A pass over a list's slots: where each said it drew, the pictures
    /// painted, and the boxes of the empty slots' hairlines.
    struct Painted {
        drew: Vec<egui::Rect>,
        pictures: Vec<(egui::Rect, CornerRadius, TextureId)>,
        empty: Vec<egui::Rect>,
    }

    /// The slots wearing `worn`, from the first down.
    fn pass(ctx: &egui::Context, worn: &[Option<&Art>]) -> Painted {
        let pal = Pal::now();
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(100.0, 400.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut painted = Painted { drew: Vec::new(), pictures: Vec::new(), empty: Vec::new() };
        let mut out = ctx.run_ui(input, |ui| {
            let slots = worn.iter().enumerate();
            painted.drew = slots.map(|(k, art)| picture(ui, Id::new("a-list-cover").with(k), slot(k), *art, 3, &pal)).collect();
        });
        out.textures_delta.clear();
        for clipped in &out.shapes {
            let Shape::Rect(r) = &clipped.shape else { continue };
            if r.fill_texture_id() != TextureId::default() {
                painted.pictures.push((r.rect, r.corner_radius, r.fill_texture_id()));
            } else if r.stroke == Stroke::new(1.0, pal.edge_strong) {
                painted.empty.push(r.rect);
            }
        }
        painted
    }

    /// Each of a list's slots wears a texture of its own, fitted to the slot
    /// and made once, whole in the slot with the corners asked for; with no
    /// picture it is the empty slot's hairline. A list that scrolls hands its
    /// slots other pictures, and each takes the last one's place, so the
    /// textures stay as many as the slots: kept under an id for each item,
    /// every cover a long queue scrolled past would be held for good.
    #[test]
    fn each_slot_keeps_one_picture_and_the_next_takes_its_place() {
        let ctx = egui::Context::default();
        let (first, second, third) = (cover(60), cover(120), cover(180));
        assert_eq!(pass(&ctx, &[None; 3]).empty, [slot(0), slot(1), slot(2)], "nothing decoded yet");
        let textures = || ctx.tex_manager().read().num_allocated();
        let before = textures();

        let p = pass(&ctx, &[Some(&first), Some(&second), None]);
        assert_eq!(p.drew, [slot(0), slot(1), slot(2)], "each says where it drew, the empty slot among them");
        let whole: Vec<(egui::Rect, CornerRadius)> = p.pictures.iter().map(|(at, corners, _)| (*at, *corners)).collect();
        assert_eq!(whole, [(slot(0), CornerRadius::same(3)), (slot(1), CornerRadius::same(3))]);
        assert_eq!(p.empty, [slot(2)]);
        let worn: Vec<TextureId> = p.pictures.iter().map(|(_, _, texture)| *texture).collect();
        assert_ne!(worn[0], worn[1], "a texture a slot");
        for texture in &worn {
            let size = ctx.tex_manager().read().meta(*texture).map(|meta| meta.size);
            assert_eq!(size, Some([64, 64]), "128 pixels halved once for a 40-pixel slot");
        }
        assert_eq!(textures(), before + 2);

        let again = pass(&ctx, &[Some(&first), Some(&second), None]);
        assert_eq!(again.pictures, p.pictures, "made once: the next pass draws the same");

        // The list moves up a row: each slot wears the next one's picture.
        let moved = pass(&ctx, &[Some(&second), Some(&third), None]);
        assert_eq!(moved.pictures.len(), 2);
        assert!(moved.pictures.iter().all(|(_, _, texture)| !worn.contains(texture)), "each slot's picture made anew");
        assert_eq!(textures(), before + 2, "and the last ones let go");
    }
}
