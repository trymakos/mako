//! Where many pictures grow and move together as one, and a page with them: Sonari's tab overview.
//! It lies over what the window draws and under the pages another engine shows, so a page's own
//! picture, as sharp as it is, can go into the place of its tile. The compositor does the motion:
//! nothing is drawn for a frame of it.

use std::collections::HashMap;

use super::*;
use windows::Foundation::TimeSpan;
use windows::UI::Composition::{CompositionClip, CompositionPropertySet, ExpressionAnimation};
use windows_numerics::Vector3;

use mako_ui::geom::RectF;

/// A picture, where it goes in the window and how large it is.
pub(crate) type Sheet<'a> = ((f32, f32), (usize, usize), &'a [u32]);

/// How what is on the stage goes from `page`, alone on it, to everything at rest: `tile` is where the
/// page is then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Travel {
    pub page: RectF,
    pub tile: RectF,
    /// The corners of the page's lower end at rest.
    pub corner: f32,
    /// How much larger everything is at rest, and how far it is moved: not at all, unless the way
    /// began in the middle of another.
    pub rest: (f32, (f32, f32)),
}

impl Travel {
    /// How much larger everything is when the page is alone.
    fn grown(&self) -> f32 {
        self.page.width.max(1.0) / self.tile.width.max(1.0)
    }
}

/// A picture on the stage.
struct Plate {
    visual: SpriteVisual,
    picture: Option<(SizeInt32, DrawingSurface)>,
}

impl Plate {
    fn new(compositor: &Compositor) -> Result<Self> {
        Ok(Self { visual: compositor.CreateSpriteVisual()?, picture: None })
    }

    /// Puts `pixels` on it, as they are at its own size and smoothly at any other.
    fn paint(&mut self, compositor: &Compositor, graphics: &CompositionGraphicsDevice, (width, height): (usize, usize), pixels: &[u32]) -> Result<()> {
        if width == 0 || height == 0 || pixels.len() < width * height {
            return Err(E_INVALIDARG.into());
        }
        let size = SizeInt32 { Width: width as i32, Height: height as i32 };
        if self.picture.as_ref().is_none_or(|(now, _)| *now != size) {
            let surface = DrawingSurface::new(graphics, size)?;
            let brush = surface.brush(compositor)?;
            brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
            self.visual.SetBrush(&brush)?;
            self.visual.SetSize(Vector2::new(width as f32, height as f32))?;
            self.picture = Some((size, surface));
        }
        self.picture.as_ref().map_or(Ok(()), |(_, surface)| surface.upload(size, pixels))
    }

    fn clear(&mut self) {
        if self.picture.take().is_some() {
            let _ = self.visual.SetBrush(None::<&windows::UI::Composition::CompositionBrush>);
        }
    }
}

pub(crate) struct StageLayer {
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    stage: ContainerVisual,
    clip: InsetClip,
    ground: SpriteVisual,
    colour: CompositionColorBrush,
    /// What clips the tiles to under the row at the top, once they are at rest.
    under: ContainerVisual,
    under_clip: InsetClip,
    /// All the tiles, which grow and move as one.
    rows: ContainerVisual,
    tiles: HashMap<u64, Plate>,
    bar: Plate,
    /// The page that goes into its tile when Sonari draws it itself, in a place as `pages`.
    sheets: ContainerVisual,
    sheet: Plate,
    /// The engine's pages, and what they are in.
    pages: ContainerVisual,
    frame: Option<ContainerVisual>,
    corners: CompositionRoundedRectangleGeometry,
    /// Where it all is, from 0 (the page) to 1 (at rest): what moves goes by it.
    along: CompositionPropertySet,
    window: (f32, f32),
    area: RectF,
    scrolled: f32,
}

const ALONG: &str = "Along";
/// How large everything is, for where it is.
const SIZE: &str = "(g + (r - g) * p.Along)";

impl HostBackdrop {
    /// A stage over what the window draws and under `pages`, made by [`Self::add_top_container`].
    /// Nothing of it is seen until [`StageLayer::show`].
    pub(crate) fn add_stage(&self, pages: &ContainerVisual) -> Result<StageLayer> {
        let compositor = self.compositor.clone();
        let container = || compositor.CreateContainerVisual();
        let (stage, under, rows, sheets) = (container()?, container()?, container()?, container()?);
        stage.SetIsVisible(false)?;
        let (clip, under_clip) = (compositor.CreateInsetClip()?, compositor.CreateInsetClip()?);
        stage.SetClip(&clip)?;
        let colour = compositor.CreateColorBrush()?;
        let ground = compositor.CreateSpriteVisual()?;
        ground.SetBrush(&colour)?;
        let (bar, sheet) = (Plate::new(&compositor)?, Plate::new(&compositor)?);
        bar.visual.SetOpacity(0.0)?;
        under.Children()?.InsertAtTop(&rows)?;
        sheets.Children()?.InsertAtTop(&sheet.visual)?;
        for visual in [ground.cast::<Visual>()?, under.cast()?, bar.visual.cast()?, sheets.cast()?] {
            stage.Children()?.InsertAtTop(&visual)?;
        }
        let frame = pages.Parent().ok();
        let children = self.root.Children()?;
        match &frame {
            Some(frame) => children.InsertBelow(&stage, frame)?,
            None => children.InsertBelow(&stage, pages)?,
        }
        let along = compositor.CreatePropertySet()?;
        along.InsertScalar(&HSTRING::from(ALONG), 1.0)?;
        Ok(StageLayer {
            corners: compositor.CreateRoundedRectangleGeometry()?,
            graphics: self.graphics.clone(),
            stage,
            clip,
            ground,
            colour,
            under,
            under_clip,
            rows,
            tiles: HashMap::new(),
            bar,
            sheets,
            sheet,
            pages: pages.clone(),
            frame,
            along,
            window: (0.0, 0.0),
            area: RectF::default(),
            scrolled: 0.0,
            compositor,
        })
    }
}

impl StageLayer {
    /// Shows the stage, in `area` of a window of this size, on a ground of `colour`.
    pub(crate) fn show(&mut self, window: (f32, f32), area: RectF, colour: u32) -> Result<()> {
        (self.window, self.area) = (window, area);
        let size = Vector2::new(window.0, window.1);
        for visual in [self.stage.cast::<Visual>()?, self.ground.cast()?, self.under.cast()?, self.sheets.cast()?] {
            visual.SetSize(size)?;
        }
        self.cut(&self.clip, area)?;
        let [_, r, g, b] = colour.to_be_bytes();
        self.colour.SetColor(Color { A: 255, R: r, G: g, B: b })?;
        self.stage.SetIsVisible(true)
    }

    /// Cuts `clip`, of something as large as the window, to `area`.
    fn cut(&self, clip: &InsetClip, area: RectF) -> Result<()> {
        clip.SetLeftInset(area.x)?;
        clip.SetTopInset(area.y)?;
        clip.SetRightInset((self.window.0 - area.right()).max(0.0))?;
        clip.SetBottomInset((self.window.1 - area.bottom()).max(0.0))
    }

    /// Nothing of the stage is seen from now on, and it keeps no picture.
    pub(crate) fn hide(&mut self) {
        let _ = self.stage.SetIsVisible(false);
        let _ = self.rest();
        self.keep(|_| false);
        self.bar.clear();
        self.sheet.clear();
    }

    /// Puts tile `id` at `at`, drawn anew with `pixels` when there are any.
    pub(crate) fn tile(&mut self, id: u64, at: (f32, f32), drawn: Option<((usize, usize), &[u32])>) -> Result<()> {
        let tile = match self.tiles.entry(id) {
            std::collections::hash_map::Entry::Occupied(tile) => tile.into_mut(),
            std::collections::hash_map::Entry::Vacant(room) => {
                let tile = room.insert(Plate::new(&self.compositor)?);
                self.rows.Children()?.InsertAtTop(&tile.visual)?;
                tile
            }
        };
        if let Some((size, pixels)) = drawn {
            tile.paint(&self.compositor, &self.graphics, size, pixels)?;
        }
        tile.visual.SetOffset(Vector3::new(at.0, at.1, 0.0))
    }

    /// Only the tiles that `stays` are kept.
    pub(crate) fn keep(&mut self, stays: impl Fn(u64) -> bool) {
        let rows = self.rows.Children();
        self.tiles.retain(|&id, tile| {
            let kept = stays(id);
            if !kept && let Ok(rows) = &rows {
                let _ = rows.Remove(&tile.visual);
            }
            kept
        });
    }

    /// Puts the row at the top at `at`, drawn anew.
    pub(crate) fn bar(&mut self, at: (f32, f32), size: (usize, usize), pixels: &[u32]) -> Result<()> {
        self.bar.paint(&self.compositor, &self.graphics, size, pixels)?;
        self.bar.visual.SetOffset(Vector3::new(at.0, at.1, 0.0))
    }

    /// The row at the top comes or goes: `late` seconds from now, in `long`.
    pub(crate) fn fade_bar(&self, seen: bool, late: f32, long: f32) -> Result<()> {
        let to = f32::from(u8::from(seen));
        let visual = self.bar.visual.cast::<Visual>()?;
        if long <= 0.0 {
            return stay_at(&visual, to);
        }
        let keys = self.compositor.CreateScalarKeyFrameAnimation()?;
        keys.InsertKeyFrameWithEasingFunction(1.0, to, &self.compositor.CreateLinearEasingFunction()?)?;
        keys.SetDuration(time(long))?;
        keys.SetDelayTime(time(late))?;
        visual.StartAnimation(&HSTRING::from("Opacity"), &keys)
    }

    /// The picture of a page that Sonari draws, at `at` of the window; none when the engine has it.
    pub(crate) fn sheet(&mut self, picture: Option<Sheet<'_>>) -> Result<()> {
        let Some((at, size, pixels)) = picture else {
            self.sheet.clear();
            return Ok(());
        };
        self.sheet.paint(&self.compositor, &self.graphics, size, pixels)?;
        self.sheet.visual.SetOffset(Vector3::new(at.0, at.1, 0.0))
    }

    /// The tiles are scrolled by `by`.
    pub(crate) fn scroll(&mut self, by: f32) -> Result<()> {
        self.scrolled = by;
        self.rows.SetOffset(Vector3::new(0.0, -by, 0.0))
    }

    /// From now on everything goes by how far along it is, between the page and the tiles. Tile
    /// `fades` is seen as much as it is far along.
    pub(crate) fn travel(&mut self, travel: &Travel, fades: Option<u64>) -> Result<()> {
        let (page, tile, grown, (rest, (right, down))) = (travel.page, travel.tile, travel.grown(), travel.rest);
        // The tiles pass under what is at the top while they move.
        self.under.SetClip(None::<&CompositionClip>)?;
        let numbers = [("g", grown), ("r", rest)];
        self.follow(&self.rows.cast()?, "Scale", &format!("Vector3({SIZE}, {SIZE}, 1)"), &numbers)?;
        let numbers = [("g", grown), ("r", rest), ("k", self.scrolled), ("x", page.x - tile.x * grown), ("y", page.y - tile.y * grown), ("a", right), ("b", down)];
        self.follow(&self.rows.cast()?, "Offset", &format!("Vector3(x + (a - x) * p.Along, y + (b - y) * p.Along - k * {SIZE}, 0)"), &numbers)?;

        let numbers = [("g", grown), ("r", rest), ("x", page.x), ("y", page.y), ("a", tile.x * rest + right), ("b", tile.y * rest + down)];
        let offset = format!("Vector3(x + (a - x) * p.Along - x * {SIZE} / g, y + (b - y) * p.Along - y * {SIZE} / g, 0)");
        for visual in [self.pages.cast::<CompositionObject>()?, self.sheets.cast()?] {
            self.follow(&visual, "Scale", &format!("Vector3({SIZE} / g, {SIZE} / g, 1)"), &numbers)?;
            self.follow(&visual, "Offset", &offset, &numbers)?;
        }
        // Its upper corners are its header's, which lies over them.
        let corner = travel.corner * grown;
        let over = corner * 2.0;
        self.corners.SetOffset(Vector2::new(page.x, page.y - over))?;
        let tall = [("w", page.width), ("h", page.height), ("t", tile.height * grown), ("o", over)];
        self.follow(&self.corners.cast()?, "Size", "Vector2(w, h + (t - h) * Clamp(p.Along, 0, 1) + o)", &tall)?;
        self.follow(&self.corners.cast()?, "CornerRadius", "Vector2(c * Clamp(p.Along, 0, 1), c * Clamp(p.Along, 0, 1))", &[("c", corner)])?;
        for visual in [&self.pages, &self.sheets] {
            visual.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&self.corners)?)?;
        }
        if let Some(frame) = &self.frame {
            frame.SetSize(Vector2::new(self.window.0, self.window.1))?;
            let clip = self.compositor.CreateInsetClip()?;
            self.cut(&clip, self.area)?;
            frame.SetClip(&clip)?;
        }
        for (&id, plate) in &self.tiles {
            if fades == Some(id) {
                self.follow(&plate.visual.cast()?, "Opacity", "Clamp(p.Along, 0, 1)", &[])?;
            } else {
                stay_at(&plate.visual, 1.0)?;
            }
        }
        Ok(())
    }

    /// How far along the page is seen whole, and from where on not at all. Seen to the end, when `None`.
    pub(crate) fn fade_page(&self, sharp: Option<(f32, f32)>) -> Result<()> {
        for visual in [&self.pages, &self.sheets] {
            match sharp {
                Some((from, to)) => self.follow(&visual.cast()?, "Opacity", "1 - Clamp((p.Along - u) / (w - u), 0, 1)", &[("u", from), ("w", to)])?,
                None => stay_at(visual, 1.0)?,
            }
        }
        Ok(())
    }

    /// `what` of `object` is `says`, of how far along everything is (`p.Along`) and of `numbers`.
    fn follow(&self, object: &CompositionObject, what: &str, says: &str, numbers: &[(&str, f32)]) -> Result<()> {
        let rule: ExpressionAnimation = self.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(says))?;
        rule.SetReferenceParameter(&HSTRING::from("p"), &self.along)?;
        for (name, number) in numbers {
            rule.SetScalarParameter(&HSTRING::from(*name), *number)?;
        }
        object.StartAnimation(&HSTRING::from(what), &rule)
    }

    /// Everything is `at` along.
    pub(crate) fn put(&self, at: f32) -> Result<()> {
        let along = self.along.cast::<CompositionObject>()?;
        along.StopAnimation(&HSTRING::from(ALONG))?;
        self.along.InsertScalar(&HSTRING::from(ALONG), at)
    }

    /// Everything goes from where it is through `places`, which are as far from one another in time,
    /// in `long` seconds.
    pub(crate) fn run(&self, places: &[f32], long: f32) -> Result<()> {
        let keys = self.compositor.CreateScalarKeyFrameAnimation()?;
        let even = self.compositor.CreateLinearEasingFunction()?;
        for (n, place) in places.iter().enumerate() {
            keys.InsertKeyFrameWithEasingFunction((n + 1) as f32 / places.len() as f32, *place, &even)?;
        }
        keys.SetDuration(time(long))?;
        self.along.cast::<CompositionObject>()?.StartAnimation(&HSTRING::from(ALONG), &keys)
    }

    /// Everything is at rest, the tiles under the row at the top, `bar` high, and the pages are where
    /// they always are.
    pub(crate) fn still(&mut self, bar: f32) -> Result<()> {
        self.sheet.clear();
        self.rest()?;
        let area = self.area;
        self.cut(&self.under_clip, RectF::new(area.x, area.y + bar, area.width, (area.height - bar).max(0.0)))?;
        self.under.SetClip(&self.under_clip)
    }

    fn rest(&mut self) -> Result<()> {
        self.put(1.0)?;
        let one = Vector3::new(1.0, 1.0, 1.0);
        for (visual, at) in [(&self.rows, -self.scrolled), (&self.pages, 0.0), (&self.sheets, 0.0)] {
            let object = visual.cast::<CompositionObject>()?;
            for what in ["Scale", "Offset"] {
                object.StopAnimation(&HSTRING::from(what))?;
            }
            stay_at(visual, 1.0)?;
            visual.SetScale(one)?;
            visual.SetOffset(Vector3::new(0.0, at, 0.0))?;
        }
        let corners = self.corners.cast::<CompositionObject>()?;
        for what in ["Size", "CornerRadius"] {
            corners.StopAnimation(&HSTRING::from(what))?;
        }
        for visual in [Some(&self.pages), Some(&self.sheets), self.frame.as_ref()].into_iter().flatten() {
            visual.SetClip(None::<&CompositionClip>)?;
        }
        for plate in self.tiles.values() {
            stay_at(&plate.visual, 1.0)?;
        }
        Ok(())
    }
}

impl Drop for StageLayer {
    fn drop(&mut self) {
        let _ = self.rest();
        if let Ok(root) = self.stage.Parent()
            && let Ok(children) = root.Children()
        {
            let _ = children.Remove(&self.stage);
        }
    }
}

fn time(seconds: f32) -> TimeSpan {
    TimeSpan { duration: (f64::from(seconds.max(0.0)) * 1e7).round() as i64 }
}
