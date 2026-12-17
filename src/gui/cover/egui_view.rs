//! A cover drawn by egui in the GUI's own window, in any slot of any of its
//! faces: the bar card's recipe, for whoever has a slot and a picture.
//!
//! An art keeps a thumbnail of 128 pixels, which fills a small slot at any
//! scale ([`picture`]). A wall's card wants more at 150 % and up
//! ([`sharp_picture`]): its picture is resampled from the bytes the art came
//! as, off the frame's thread (window/covers.rs), and the thumbnail stands
//! until it lands. The face only says what its slots want, a list of
//! [`Want`]s, and reads what there is through a [`Sharpener`]; the chrome's
//! host hands the list over once a pass (src/gui/chrome.rs).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use egui::epaint::StrokeKind;
use egui::{Id, Stroke, TextureHandle, Ui, vec2};

use crate::gui::window::studio::{self, Pal};
use crate::tui::art::Art;

/// A slot that wants this much more than the thumbnail holds asks for the
/// sharper copy: a few percent is rounding, not blur.
const SHARPER: f32 = 1.05;

/// A sharper copy by what it is of and how large: the art, by the id that
/// stands whatever bytes are behind it ([`Art::id`]), and the box it is
/// fitted into, the slot's, in physical pixels. Never by the bytes'
/// ([`Art::source_id`]): when a song of an album on the wall starts, the
/// original takes the place of the server's small copy behind the same
/// picture, and by that name its card would go back to the thumbnail and be
/// sharpened again at every such change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SharpKey {
    pub art: u64,
    pub size: (u32, u32),
}

impl SharpKey {
    /// What names the sharper copy in its slot, where the art's own id names
    /// the thumbnail (`studio::texture`).
    fn named(&self) -> u64 {
        hashed(self)
    }
}

/// What a slot on screen wants sharper, one of the list the face says.
#[derive(Clone)]
pub(crate) struct Want {
    pub key: SharpKey,
    /// The bytes it is made from. None where the slot wears the copy already:
    /// nothing is asked then, and it is on the list so that it is kept.
    pub source: Option<Arc<[u8]>>,
    /// Hard-edged ([`Art::is_crisp`]): resampled and sampled by nearest
    /// neighbour.
    pub crisp: bool,
}

/// Where the sharper copies are: the window's board (window/covers.rs),
/// whose worker makes them. The textures are of one egui context, the one
/// whose pass asks.
pub(crate) trait Sharpener {
    /// The copy `key` names, where it has been made; None while it has not,
    /// and for bytes that would not decode.
    fn sharp(&self, ctx: &egui::Context, key: SharpKey) -> Option<TextureHandle>;
}

fn hashed(of: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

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
        let halvings = halvings(ui, slot, art);
        thumbnail(ui, id.with(halvings), art.id(), art, halvings)
    });
    in_slot(ui, slot, picture.as_ref(), radius, pal)
}

/// [`picture`] for a slot that may want more pixels than the thumbnail's: it
/// wears the copy `sharper` has made for its size, and the thumbnail until
/// there is one, each under the slot's one texture `id`, so a slot holds one
/// texture whichever it wears. Returns where it drew and what the slot
/// wants, for the face's list; nothing where the thumbnail fills it, where
/// the art kept no bytes, or with no `sharper` at all. A slot that wears its
/// copy asks for nothing, whoever else holds the texture.
pub(crate) fn sharp_picture(
    ui: &Ui,
    id: Id,
    slot: egui::Rect,
    art: Option<&Art>,
    radius: u8,
    sharper: Option<&dyn Sharpener>,
    pal: &Pal,
) -> (egui::Rect, Option<Want>) {
    let Some(art) = art else { return (in_slot(ui, slot, None, radius, pal), None) };
    let ctx = ui.ctx();
    let wanted = sharper.zip(sharp_size(art, slot, ctx.pixels_per_point()));
    let mut want = None;
    let mut sharp = None;
    if let Some((sharper, size)) = wanted {
        let key = SharpKey { art: art.id(), size };
        sharp = studio::kept_texture(ctx, id, key.named());
        if sharp.is_none() {
            sharp = sharper.sharp(ctx, key);
            if let Some(texture) = &sharp {
                studio::keep_texture(ctx, id, key.named(), texture);
            }
        }
        want = Some(Want { key, source: sharp.is_none().then(|| art.source_shared()), crisp: art.is_crisp() });
    }
    let texture = sharp.or_else(|| {
        let halvings = halvings(ui, slot, art);
        let key = if halvings == 0 { art.id() } else { hashed(&(art.id(), halvings)) };
        thumbnail(ui, id, key, art, halvings)
    });
    (in_slot(ui, slot, texture.as_ref(), radius, pal), want)
}

/// The pictures of the slots `id.with(0..count)` are this pass's, and those
/// of the slots past them that an earlier pass drew are let go: after a
/// large window's page its slots would hold their textures for the session
/// (the cells' rule, audit #95). `count` is 0 in a pass that draws none of
/// them.
pub(crate) fn keep_slots(ctx: &egui::Context, id: Id, count: usize) {
    let drew: usize = ctx.data(|d| d.get_temp(id)).unwrap_or(0);
    for k in count..drew {
        studio::let_texture_go(ctx, id.with(k));
    }
    if drew != count {
        ctx.data_mut(|d| d.insert_temp(id, count));
    }
}

/// The box a sharper copy of `art` is fitted into for `slot` at `ppp` pixels
/// a point, the slot's own in pixels; None where the thumbnail fills the
/// slot, or there are no bytes to make one from. The thumbnail is fitted into
/// the slot first and the longest sides compared: held to its shorter one,
/// every cover that is not square would be decoded at 125 % for nothing.
///
/// A rect keeps its edges, so one slot's side comes out a hair over or under
/// another's of the same points by where it stands. A hundredth of a pixel
/// off takes that away before it is compared or rounded up: every card of a
/// wall asks for one size, and a cover that moves to another card finds the
/// copy it wore.
fn sharp_size(art: &Art, slot: egui::Rect, ppp: f32) -> Option<(u32, u32)> {
    let (w, h) = (art.width() as f32, art.height() as f32);
    let (across, down) = (slot.width() * ppp - 0.01, slot.height() * ppp - 0.01);
    if art.source().is_empty() || (across / w).min(down / h) <= SHARPER {
        return None;
    }
    let px = |side: f32| side.ceil().max(1.0) as u32;
    Some((px(across), px(down)))
}

/// How many times `art`'s thumbnail is halved to be drawn in `slot`; never
/// where its pixels should stay squares.
fn halvings(ui: &Ui, slot: egui::Rect, art: &Art) -> u32 {
    let size = vec2(art.width() as f32, art.height() as f32);
    if art.is_crisp() { 0 } else { studio::halvings(size, slot, ui.ctx().pixels_per_point()) }
}

/// `art`'s thumbnail as the texture kept under `id` while it is of `key`,
/// halved `halvings` times.
fn thumbnail(ui: &Ui, id: Id, key: u64, art: &Art, halvings: u32) -> Option<TextureHandle> {
    studio::texture(ui.ctx(), id, key, art.is_crisp(), || {
        let mut image = egui::ColorImage::from_rgb([art.width() as usize, art.height() as usize], art.rgb());
        for _ in 0..halvings {
            image = studio::halved(&image);
        }
        Some(image)
    })
}

/// `texture` whole in `slot` with corners of `radius`, or the empty slot's
/// hairline. Returns where it drew.
fn in_slot(ui: &Ui, slot: egui::Rect, texture: Option<&TextureHandle>, radius: u8, pal: &Pal) -> egui::Rect {
    match texture {
        Some(texture) => studio::picture_in(ui, slot, texture, radius),
        None => {
            ui.painter().rect_stroke(slot, studio::square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
            slot
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::{CornerRadius, Shape};
    use egui::{Pos2, TextureId, ViewportId, pos2};

    use super::*;
    use crate::gui::window::ByHand;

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

    /// A cover as a server sends one, `w` by `h` pixels of `shade`: an art
    /// that keeps its bytes.
    fn photo(w: u32, h: u32, shade: u8) -> Art {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(w, h, image::Rgb([shade; 3])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        crate::tui::art::decode(&png.into_inner()).expect("a picture")
    }

    /// A wall's card `k`: 96 points square, the next 112 to its right.
    fn card(k: usize) -> egui::Rect {
        egui::Rect::from_min_size(pos2(8.0 + 112.0 * k as f32, 8.0), vec2(96.0, 96.0))
    }

    const CARDS: &str = "a-wall-cover";

    /// A window at `ppp` pixels a point whose cards' sharper copies are made
    /// when a test says so.
    struct Wall {
        ctx: egui::Context,
        ppp: f32,
        made: ByHand,
    }

    impl Wall {
        fn at(ppp: f32) -> Wall {
            Wall { ctx: egui::Context::default(), ppp, made: ByHand::default() }
        }

        /// A pass over cards wearing `worn`, and its list published: the
        /// texture each card with a picture wears, how many pixels it has, and
        /// whether its slot asked for a copy.
        fn pass(&self, worn: &[Option<&Art>]) -> Vec<(TextureId, [usize; 2], bool)> {
            let pal = Pal::now();
            let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 120.0));
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.ppp);
            let mut wants = Vec::new();
            let mut out = self.ctx.run_ui(input, |ui| {
                wants = worn
                    .iter()
                    .enumerate()
                    .map(|(k, art)| {
                        let (drew, want) = sharp_picture(ui, Id::new(CARDS).with(k), card(k), *art, 3, Some(&self.made), &pal);
                        assert!(card(k).expand(0.01).contains_rect(drew), "{drew:?} in its slot");
                        want
                    })
                    .collect();
            });
            out.textures_delta.clear();
            let painted = out.shapes.iter().filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill_texture_id() != TextureId::default() => Some(r.fill_texture_id()),
                _ => None,
            });
            let asked = |k: usize| wants[k].as_ref().is_some_and(|want| want.source.is_some());
            let drawn = (0..worn.len()).filter(|k| worn[*k].is_some()).map(asked);
            let shown = painted
                .zip(drawn)
                .map(|(texture, asked)| (texture, self.ctx.tex_manager().read().meta(texture).expect("a texture").size, asked))
                .collect();
            self.made.publish(wants.into_iter().flatten().collect());
            shown
        }

        fn textures(&self) -> usize {
            self.ctx.tex_manager().read().num_allocated()
        }
    }

    /// At 200 % a card's slot is 192 pixels and the thumbnail 128: the card
    /// wears the thumbnail while its copy is made, then the copy, fitted to
    /// the slot, and asks once. The landed copy is a reason to draw until the
    /// pass that takes it. The slot holds one texture, whichever it wears. A
    /// copy handed in under the thumbnail's own name never reached the screen
    /// (the slot kept what it had); one asked for at every pass would be
    /// decoded for ever.
    #[test]
    fn a_card_wears_its_thumbnail_until_the_sharper_copy_lands_and_asks_once() {
        let wall = Wall::at(2.0);
        let art = photo(256, 256, 90);
        assert!(!wall.pass(&[None]).iter().any(|_| true), "no picture yet, nothing asked");
        let before = wall.textures();

        let [(thumb, size, asked)] = wall.pass(&[Some(&art)])[..] else { panic!("one card") };
        assert_eq!((size, asked), ([128, 128], true), "the thumbnail, and a copy asked for");
        assert!(!wall.made.has_news());
        let [(still, size, _)] = wall.pass(&[Some(&art)])[..] else { panic!("one card") };
        assert_eq!((still, size), (thumb, [128, 128]), "and so it stands while the copy is made");

        assert_eq!(wall.made.make_one(), Some(SharpKey { art: art.id(), size: (192, 192) }));
        assert!(wall.made.has_news(), "landed: the next frame draws");
        let [(sharp, size, asked)] = wall.pass(&[Some(&art)])[..] else { panic!("one card") };
        assert_eq!((size, asked), ([192, 192], false), "the copy, and nothing more asked");
        assert!(!wall.made.has_news() && wall.made.make_one().is_none());
        assert_eq!(wall.textures(), before + 1, "one texture: the thumbnail's is gone");
        assert_eq!(wall.pass(&[Some(&art)]), [(sharp, [192, 192], false)], "taken once: the next pass draws the same");
    }

    /// Nothing is asked where the thumbnail has the pixels the slot draws, a
    /// few percent short or not, at 100 and 125 %; where the art kept no
    /// bytes; or for an oblong cover whose longest side the thumbnail fills:
    /// held to its shorter one, a wall at 125 % would decode every cover
    /// that is not square, for nothing. At 150 % the copy is asked for, and
    /// an oblong one's in the slot's square, its own shape kept.
    #[test]
    fn a_slot_the_thumbnail_fills_and_a_cover_with_no_bytes_ask_for_nothing() {
        let (square, oblong, bare) = (photo(256, 256, 90), photo(512, 256, 90), cover(90));
        for ppp in [1.0, 1.25] {
            let wall = Wall::at(ppp);
            let shown = wall.pass(&[Some(&square), Some(&oblong), Some(&bare)]);
            let sizes: Vec<_> = shown.iter().map(|(_, size, asked)| (*size, *asked)).collect();
            assert_eq!(sizes, [([128, 128], false), ([128, 64], false), ([128, 128], false)], "at {ppp}");
            assert!(wall.made.make_one().is_none(), "at {ppp}");
        }
        let wall = Wall::at(1.5);
        let shown = wall.pass(&[Some(&square), Some(&oblong), Some(&bare)]);
        assert_eq!(shown.iter().map(|(_, _, asked)| *asked).collect::<Vec<_>>(), [true, true, false]);
        while let Some(key) = wall.made.make_one() {
            assert_eq!(key.size, (144, 144), "the slot's square");
        }
        let sizes: Vec<_> = wall.pass(&[Some(&square), Some(&oblong), Some(&bare)]).iter().map(|(_, size, _)| *size).collect();
        assert_eq!(sizes, [[144, 144], [144, 72], [128, 128]]);
    }

    /// Every card of a wall asks for one size, wherever on the window its
    /// slot starts: its right edge less its left is a hair over 96 points
    /// from some pixels, and rounded up that was a copy a pixel wider, made
    /// anew for a cover a filter had only moved. At 140 % the thumbnail is
    /// the very most it is drawn at, and no card asks.
    #[test]
    fn a_slot_asks_for_one_size_from_every_pixel_it_can_start_on() {
        let art = photo(256, 256, 90);
        for (ppp, side) in [(1.4, None), (1.5, Some(144)), (1.75, Some(168)), (2.0, Some(192)), (2.25, Some(216)), (2.5, Some(240)), (3.0, Some(288))] {
            for pixel in 0..3840 {
                let at = pixel as f32 / ppp;
                let slot = egui::Rect::from_min_size(pos2(at, at), vec2(96.0, 96.0));
                assert_eq!(sharp_size(&art, slot, ppp), side.map(|side| (side, side)), "at {ppp}, from pixel {pixel}");
            }
        }
    }

    /// The bar fetches the original of the album whose song starts, and the
    /// art on the wall takes its bytes while it stays the same picture
    /// (`Art::sharpened`): a card already sharp keeps its texture and asks for
    /// nothing. Named by its bytes, it went back to the blurred thumbnail and
    /// was sharpened again at every change of song.
    #[test]
    fn a_sharp_card_keeps_its_picture_when_the_original_arrives() {
        let wall = Wall::at(2.0);
        let art = photo(256, 256, 90);
        wall.pass(&[Some(&art)]);
        assert!(wall.made.make_one().is_some());
        let [(sharp, size, _)] = wall.pass(&[Some(&art)])[..] else { panic!("one card") };
        assert_eq!(size, [192, 192]);
        let original = art.clone().sharpened(photo(640, 640, 90));
        assert_ne!(original.source_id(), art.source_id(), "other bytes behind it");
        assert_eq!(wall.pass(&[Some(&original)]), [(sharp, [192, 192], false)]);
        assert!(wall.made.make_one().is_none());
    }

    /// Two cards of one cover want one copy, and it is made once. A page
    /// turned to and back finds its copies made: they are worn at once, with
    /// nothing asked. A cover that left while its copy was asked for (the
    /// server's cache dropped the art) leaves nothing to make.
    #[test]
    fn a_page_turned_back_to_is_sharp_at_once_and_a_cover_gone_is_not_made() {
        let wall = Wall::at(2.0);
        let (one, two, three) = (photo(256, 256, 60), photo(256, 256, 120), photo(256, 256, 180));
        let sizes = |shown: Vec<(TextureId, [usize; 2], bool)>| shown.iter().map(|(_, size, asked)| (size[0], *asked)).collect::<Vec<_>>();
        wall.pass(&[Some(&one), Some(&one), Some(&two)]);
        let made: Vec<u64> = std::iter::from_fn(|| wall.made.make_one()).map(|key| key.art).collect();
        assert_eq!(made, [one.id(), two.id()], "in the order drawn, the cover on two cards once");
        assert_eq!(sizes(wall.pass(&[Some(&one), Some(&one), Some(&two)])), [(192, false); 3]);

        assert_eq!(sizes(wall.pass(&[Some(&three)])), [(128, true)], "the next page");
        assert_eq!(sizes(wall.pass(&[Some(&one), Some(&one), Some(&two)])), [(192, false); 3], "and back, sharp at once");
        assert!(wall.made.make_one().is_none(), "the page turned past wants nothing");

        wall.pass(&[Some(&three)]);
        wall.pass(&[None]);
        assert!(wall.made.make_one().is_none(), "its art dropped while asked for");
    }

    /// A pass keeps the textures of the slots it draws and lets go of those
    /// past them that an earlier one drew, all of them once it draws none. A
    /// 4K window's four hundred cards would otherwise hold their textures for
    /// the session once the window shrank.
    #[test]
    fn a_smaller_page_lets_the_slots_past_it_go() {
        let wall = Wall::at(1.0);
        let art = cover(60);
        let id = Id::new(CARDS);
        wall.pass(&[None]);
        let before = wall.textures();
        wall.pass(&[Some(&art), Some(&art), Some(&art)]);
        keep_slots(&wall.ctx, id, 3);
        assert_eq!(wall.textures(), before + 3);
        wall.pass(&[Some(&art)]);
        keep_slots(&wall.ctx, id, 1);
        assert_eq!(wall.textures(), before + 1, "a card's alone");
        keep_slots(&wall.ctx, id, 1);
        assert_eq!(wall.pass(&[Some(&art)]).len(), 1);
        keep_slots(&wall.ctx, id, 0);
        assert_eq!(wall.textures(), before, "no wall: none");
    }
}
