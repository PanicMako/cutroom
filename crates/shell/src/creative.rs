//! Portable creator preferences and local assets. The style collection contains
//! metrics only. Logos, LUTs and user-selected templates live in a separate library.
use crate::{
    app::{Busy, Dialog, Studio},
    player::Player,
    review::profile,
    worker::{Bus, Message, Picker},
};
use anyhow::{Context, Result, ensure};
use egui::{Align, Align2, Layout, Rect, ScrollArea, Sense, TextEdit, Ui, vec2};
use media_brain::{Bin, Index, Library};
use planner::{BrandKit, CaptionLook, Collection, Grade, Hook, MusicMood, SeriesKit, Template};
use project::Project;
use std::{
    fs,
    path::{Path, PathBuf},
};
use style_lib::{DropOff, StyleCard, Taste};
use ui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SaveAs {
    #[default]
    Template,
    Series,
    Brand,
}
pub struct HookPreview {
    pub temp: tempfile::TempDir,
    pub index: usize,
}
pub struct Creative {
    pub saved: Collection,
    pub blend: Option<usize>,
    pub percent: u8,
    pub style_name: String,
    pub save_name: String,
    pub save_as: SaveAs,
    pub hooks: Vec<Hook>,
    pub drops: Vec<DropOff>,
    pub current_hook: usize,
    pub preview: Option<HookPreview>,
    pub player: Player,
    pub script: String,
    pub use_suggestion: bool,
}
impl Default for Creative {
    fn default() -> Self {
        Self {
            saved: Default::default(),
            blend: None,
            percent: 60,
            style_name: "My reference".into(),
            save_name: String::new(),
            save_as: SaveAs::Template,
            hooks: vec![],
            drops: vec![],
            current_hook: 0,
            preview: None,
            player: Player::default(),
            script: String::new(),
            use_suggestion: false,
        }
    }
}

pub struct LocalLibrary {
    pub cards: Vec<StyleCard>,
    pub taste: Taste,
    pub creative: Creative,
}
impl LocalLibrary {
    pub fn open(lib: &Library) -> Result<Self> {
        let dir = profile();
        let taste = Taste::load(&dir)?;
        let mut cards = style_lib::starters().to_vec();
        cards.push(taste.card.clone());
        let styles = dir.join("styles");
        if styles.is_dir() {
            let mut files = fs::read_dir(styles)?
                .flatten()
                .map(|e| e.path())
                .collect::<Vec<_>>();
            files.sort();
            for path in files {
                if path.extension().is_some_and(|e| e == "json")
                    && let Ok(card) = StyleCard::read(&path)
                {
                    cards.push(card);
                }
            }
        }
        let creative = Creative {
            hooks: planner::hooks(lib),
            saved: Collection::load(&dir)?,
            ..Creative::default()
        };
        Ok(Self {
            cards,
            taste,
            creative,
        })
    }
}

fn asset_record(p: &Project, file: &Path, source: &str) -> Result<()> {
    let path = p.scoped(Path::new("assets.json"))?;
    let mut assets: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path)?)?;
    let name = file.strip_prefix(&p.root)?;
    if !assets.iter().any(|a| a["path"] == serde_json::json!(name)) {
        assets.push(serde_json::json!({"path":name,"source":source,"license":"User supplied, rights unverified"}));
        project::save_json(&path, &assets)?;
    }
    Ok(())
}
fn import_logo(path: &Path, dir: &Path) -> Result<String> {
    ensure!(
        media_brain::can_import(path) && path.metadata()?.len() <= 32 * 1024 * 1024,
        "Choose a smaller graphic."
    );
    let (w, h) = image::image_dimensions(path)?;
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 24_000_000,
        "Choose a smaller graphic."
    );
    let image = image::open(path)?;
    let logo = if w > 512 {
        image.resize(512, 2048, image::imageops::FilterType::Lanczos3)
    } else {
        image
    };
    fs::create_dir_all(dir)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    logo.save_with_format(tmp.path(), image::ImageFormat::Png)?;
    let key = media_brain::hash(tmp.path())?;
    tmp.persist(dir.join(format!("{key}.png")))?;
    Ok(key)
}
fn remember_logo(p: &Project, kit: &mut BrandKit, lib: &Library, dir: &Path) -> Result<()> {
    if let Some(m) = kit.logo(lib) {
        let source = m.path.strip_prefix(&p.root)?;
        let local = p.scoped(source)?;
        ensure!(
            m.sha256 == media_brain::hash(&local)?,
            "Relink the logo before saving."
        );
        kit.logo = Some(import_logo(&local, &dir.join("logos"))?);
    }
    Ok(())
}
pub fn attach_assets(p: &Project, lib: &Library, kit: &BrandKit, bus: &Bus) -> Result<()> {
    kit.validate()?;
    let dir = profile();
    if let Some(key) = &kit.lut
        && kit.grade == Grade::Imported
    {
        render_farm::grade::attach_lut(p, key, &dir)?;
        asset_record(
            p,
            &p.root.join(format!("craft/grade/{key}.cube")),
            "Local brand color table",
        )?;
    }
    if kit.use_logo
        && let Some(key) = &kit.logo
        && !lib.media.iter().any(|m| m.sha256 == *key)
    {
        let logo = dir.join("logos").join(format!("{key}.png"));
        ensure!(
            media_brain::hash(&logo)? == *key,
            "Choose the original logo."
        );
        let path = p.scoped(Path::new(&format!("media/brand-{key}.png")))?;
        project::atomic_write(&path, &fs::read(logo)?)?;
        asset_record(p, &path, "Local brand logo")?;
        let mut db = Index::open(&p.root)?;
        let mut updated = db.scan(
            &p.root.join("media"),
            &media_brain::Speech::load(p)?.options(),
            |_| {},
        )?;
        updated.lines = lib.lines.clone();
        db.store(&updated, false)?;
        let media = updated
            .media
            .iter()
            .find(|m| m.sha256 == *key && m.bin == Bin::Graphic)
            .context("Choose a PNG logo.")?;
        let texture = bus.texture(&media.path, 256)?;
        bus.send(Message::Logo(updated, key.clone(), texture));
    }
    Ok(())
}

impl Studio {
    pub fn select_card(&mut self, card: StyleCard) {
        self.style = self
            .cards
            .iter()
            .position(|existing| existing.id == card.id)
            .unwrap_or_else(|| {
                self.cards.push(card);
                self.cards.len() - 1
            });
        self.creative.blend = None;
    }
    pub fn blended(&self) -> Result<StyleCard> {
        let main = self.cards.get(self.style).context("Choose a style.")?;
        if let Some(other) = self.creative.blend.and_then(|i| self.cards.get(i)) {
            let weight = f64::from(self.creative.percent) / 100.;
            style_lib::blend("Custom blend", &[(main, weight), (other, 1. - weight)])
        } else {
            Ok(main.clone())
        }
    }
    pub fn creative_pick(&mut self, mode: Picker, paths: Vec<PathBuf>) {
        let Some(p) = self.project.clone() else {
            return;
        };
        match mode {
            Picker::Style | Picker::StyleFolder => {
                let name = self.creative.style_name.trim().to_owned();
                self.start(Busy::Style, "Measuring the reference rhythm");
                self.bus.do_work("The style could not be measured. Choose playable local videos and a short name.", move |bus| {
                    let card = style_lib::analyze_many(&paths, &name)?;
                    card.save(&profile().join("styles"))?;
                    bus.send(Message::Style(Box::new(card)));
                    Ok(())
                });
            }
            Picker::Logo => {
                self.start(Busy::Style, "Adding the logo");
                self.bus.do_work(
                    "The logo could not be added. Choose a PNG or JPEG under 24 megapixels.",
                    move |bus| {
                        let key = import_logo(&paths[0], &profile().join("logos"))?;
                        let lib = Index::open(&p.root)?.load()?;
                        if let Some(m) = lib.media.iter().find(|m| m.sha256 == key) {
                            let tex = bus.texture(&m.path, 256)?;
                            bus.send(Message::Logo(lib, key, tex));
                        } else {
                            attach_assets(
                                &p,
                                &lib,
                                &BrandKit {
                                    logo: Some(key),
                                    ..Default::default()
                                },
                                bus,
                            )?;
                        }
                        Ok(())
                    },
                );
            }
            Picker::Lut => {
                self.start(Busy::Style, "Checking the color look");
                self.bus.do_work(
                    "This color look could not be read. Choose a complete 3D .cube file.",
                    move |bus| {
                        let key = render_farm::grade::import_lut(&p, &paths[0], &profile())?;
                        asset_record(
                            &p,
                            &p.root.join(format!("craft/grade/{key}.cube")),
                            "Local brand color table",
                        )?;
                        bus.send(Message::Lut(key));
                        Ok(())
                    },
                );
            }
            Picker::Analytics => {
                self.start(Busy::Style, "Checking audience retention");
                self.bus.do_work("Retention could not be read. Choose your own CSV with seconds and retention percentages.", move |bus| {
                    ensure!(paths[0].metadata()?.len() <= 4 * 1024 * 1024, "Choose a smaller file.");
                    let drops = style_lib::drop_offs(&fs::read_to_string(&paths[0])?)?;
                    bus.send(Message::DropOffs(drops));
                    Ok(())
                });
            }
            _ => (),
        }
    }
    pub fn save_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal_wrapped(|ui| {
            for (which, title) in [
                (SaveAs::Template, "Template"),
                (SaveAs::Series, "Series kit"),
                (SaveAs::Brand, "Brand kit"),
            ] {
                if (self.approved || which == SaveAs::Brand)
                    && choice(ui, t, title, which == self.creative.save_as)
                {
                    self.creative.save_as = which;
                }
            }
        });
        let kind = self.creative.save_as;
        ui.label(label(
            match kind {
                SaveAs::Template => {
                    "Reuse this version’s structure, pacing, mix and look with new footage."
                }
                SaveAs::Series => {
                    "Keep the opening, captions, grade and rhythm consistent across episodes."
                }
                SaveAs::Brand => {
                    "Reuse the logo, colors, fonts, titles, captions and sound preferences."
                }
            },
            13.,
            t.muted,
        ));
        ui.add_space(5.);
        ui.add(
            TextEdit::singleline(&mut self.creative.save_name)
                .hint_text("Give it a name")
                .desired_width(f32::INFINITY)
                .char_limit(64),
        );
        let name = self.creative.save_name.trim().to_owned();
        let saved = &self.creative.saved;
        let exists = match kind {
            SaveAs::Template => saved.templates.iter().any(|t| t.name == name),
            SaveAs::Series => saved.series.iter().any(|t| t.name == name),
            SaveAs::Brand => saved.brands.iter().any(|t| t.name == name),
        };
        if exists {
            ui.label(label(
                "This name is already in your library. Change it to keep both.",
                13.,
                t.warning,
            ));
        } else if !name.is_empty() && !planner::valid_name(&name) {
            ui.label(label(
                "Use letters, numbers, spaces or a hyphen.",
                13.,
                t.warning,
            ));
        }
        ui.add_space(6.);
        ui.horizontal(|ui| {
            if ghost(ui, t, "Cancel") {
                self.dialog = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(planner::valid_name(&name) && self.busy.is_none(), |ui| {
                        action(
                            ui,
                            t,
                            if exists {
                                "Replace saved item"
                            } else {
                                "Save to library"
                            },
                        )
                    })
                    .inner
                {
                    self.save_creative(kind, name);
                }
            });
        });
    }
    pub fn begin_save(&mut self, kind: SaveAs) {
        self.creative.save_as = kind;
        self.creative.save_name.clear();
        self.dialog = Some(Dialog::Save);
    }
    fn save_creative(&mut self, kind: SaveAs, name: String) {
        let Some(p) = self.project.clone() else {
            return;
        };
        let plan = self.plans.get(self.selected).cloned();
        let mut brief = self.brief.clone();
        self.start(Busy::Style, "Saving to your library");
        self.dialog = None;
        self.bus.do_work(
            "The item could not be saved. Check its name, logo and color settings.",
            move |bus| {
                let dir = profile();
                fs::create_dir_all(&dir)?;
                let guard = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(dir.join("collection.lock"))?;
                guard.lock()?;
                let mut collection = Collection::load(&dir)?;
                let lib = Index::open(&p.root)?.load()?;
                let mut brand = brief.look().clone();
                remember_logo(&p, &mut brand, &lib, &dir)?;
                brief.brand = brand.clone();
                if let Some(series) = brief.series.as_mut() {
                    series.brand = brand.clone();
                }
                match kind {
                    SaveAs::Template => collection.add_template(Template::capture(
                        &name,
                        &plan.context("Choose a cut.")?,
                        &lib,
                        &brief,
                    )?),
                    SaveAs::Series => collection.add_series(SeriesKit::capture(
                        &name,
                        &plan.context("Choose a cut.")?,
                        &brief,
                    )?),
                    SaveAs::Brand => {
                        brand.name = name;
                        collection.add_brand(brand);
                    }
                }
                collection.save(&dir)?;
                bus.send(Message::Saved(collection));
                Ok(())
            },
        );
    }
    pub fn script_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label("Edit the script below or build one from the words in your footage. The original files stay untouched.", 13., t.muted));
        if ghost(ui, t, "Write one for me from the footage") {
            self.creative.script = planner::script_from_footage(&self.lib)
                .into_iter()
                .map(|l| l.text)
                .collect::<Vec<_>>()
                .join("\n");
            self.creative.use_suggestion = true;
        }
        if self.creative.use_suggestion && self.creative.script.is_empty() {
            ui.label(label(
                "No speech found. Add a script or import a take with dialogue.",
                13.,
                t.warning,
            ));
        }
        ScrollArea::vertical().max_height(260.).show(ui, |ui| {
            ui.add(
                TextEdit::multiline(&mut self.creative.script)
                    .desired_rows(9)
                    .desired_width(f32::INFINITY)
                    .hint_text("Write one idea per line")
                    .char_limit(200_000),
            );
        });
        ui.horizontal(|ui| {
            if ghost(ui, t, "Cancel") {
                self.dialog = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Match to footage")
                    && self.check_drafts(false)
                    && let Some(p) = self.project.clone()
                {
                    let script = self.creative.script.clone();
                    self.start(Busy::Style, "Matching words to footage");
                    self.dialog = None;
                    self.bus.do_work(
                        "The script could not be saved. Check the project folder and retry.",
                        move |bus| store_script(&p, &script, bus),
                    );
                }
            });
        });
    }
}
pub fn store_script(p: &Project, script: &str, bus: &Bus) -> Result<()> {
    let mut index = Index::open(&p.root)?;
    let mut library = index.load()?;
    library.set_script(script);
    planner::Inputs::invalidate(p)?;
    project::atomic_write(&p.scoped(Path::new("media/script.md"))?, script.as_bytes())?;
    index.replace_script(&library)?;
    bus.send(Message::UpdatedLibrary(library));
    Ok(())
}

impl Studio {
    pub fn style_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(heading(
            "Drop the video files you want to learn from.",
            15.,
            t.text,
        ));
        ui.label(label(
            "Only style measurements are saved. Reference footage stays out of your project.",
            13.,
            t.muted,
        ));
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.creative.style_name)
                    .desired_width(200.)
                    .hint_text("Name this style")
                    .char_limit(48),
            );
            for (text, mode) in [
                ("Choose videos", Picker::Style),
                ("Choose folder", Picker::StyleFolder),
            ] {
                if button(ui, t, text, Some(Icon::Folder), Kind::Secondary).clicked() {
                    self.bus.pick(mode);
                }
            }
        });
        ui.add_space(6.);
        line(ui, t);
        ui.label(heading("Main style", 14., t.text));
        ScrollArea::vertical()
            .id_salt("primary-styles")
            .max_height(95.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, c) in self.cards.iter().enumerate() {
                        if choice(ui, t, &c.name, i == self.style) {
                            self.style = i;
                            if self.creative.blend == Some(i) {
                                self.creative.blend = None;
                            }
                        }
                    }
                });
            });
        ui.label(heading("Blend with", 14., t.text));
        ScrollArea::vertical()
            .id_salt("secondary-styles")
            .max_height(95.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if choice(ui, t, "None", self.creative.blend.is_none()) {
                        self.creative.blend = None;
                    }
                    for (i, c) in self.cards.iter().enumerate() {
                        if i != self.style && choice(ui, t, &c.name, self.creative.blend == Some(i))
                        {
                            self.creative.blend = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = self.creative.blend {
            ui.horizontal_wrapped(|ui| {
                ui.label(label(&self.cards[self.style].name, 13., t.muted));
                ui.add(egui::Slider::new(&mut self.creative.percent, 0..=100).show_value(false));
                ui.label(label(
                    format!(
                        "{}%  /  {}%  {}",
                        self.creative.percent,
                        100 - self.creative.percent,
                        self.cards[i].name
                    ),
                    13.,
                    t.text,
                ));
            });
        }
        if let Ok(c) = self.blended() {
            card(t, 12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading(
                    format!(
                        "{:.2} s median shot   ·   {:.0} cuts/min   ·   {:.0} words per line",
                        c.pacing.median_shot_s, c.pacing.cuts_per_min, c.captions.words_per_line
                    ),
                    13.,
                    t.text,
                ));
                ui.label(label(
                    format!(
                        "My style learns locally from {} picks, {} rejections and {} comments.",
                        self.taste.picks, self.taste.rejections, self.taste.comments
                    ),
                    12.,
                    t.muted,
                ));
            });
        }
        ui.horizontal(|ui| {
            ui.label(label("Hint", 12., t.dim));
            ui.add(egui::Slider::new(&mut self.brief.strength, 0.0..=1.0).show_value(false));
            ui.label(label("Match closely", 12., t.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Done") {
                    self.dialog = None;
                }
            });
        });
    }
    pub fn brand_dialog(&mut self, ui: &mut Ui) {
        use crate::brief::{options, row_title};
        let t = self.t;
        let locked = self.brief.series.is_some();
        if locked {
            ui.label(label(
                "A series kit locks this look. Unlock the series in Brief to change it.",
                13.,
                t.warning,
            ));
        }
        let kit = &mut self.brief.brand;
        let bg = color(&kit.background, t.well);
        let fg = color(&kit.foreground, t.text);
        let detail = color(&kit.accent, t.accent);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 86.), Sense::hover());
        ui.painter().rect_filled(r, 18, bg);
        let p = ui.painter().with_clip_rect(r.shrink(10.));
        let text = if kit.intro.trim().is_empty() {
            "Your opening title"
        } else {
            &kit.intro
        };
        p.rect_filled(
            Rect::from_min_size(r.left_top() + vec2(19., 17.), vec2(5., 52.)),
            3,
            detail,
        );
        p.text(
            r.left_center() + vec2(38., -10.),
            Align2::LEFT_CENTER,
            text,
            bold(19.),
            fg,
        );
        p.text(
            r.left_center() + vec2(38., 15.),
            Align2::LEFT_CENTER,
            format!(
                "{} captions    /    {} color    /    {} music",
                kit.captions.label(),
                kit.grade.label(),
                kit.music.label()
            ),
            regular(12.),
            fg,
        );
        if let Some(media) = kit.logo(&self.lib)
            && let Some(tex) = self.pictures.get(&media.id)
        {
            let rect = Rect::from_center_size(r.right_center() - vec2(48., 0.), vec2(46., 46.));
            egui::Image::from_texture(tex)
                .fit_to_exact_size(rect.size())
                .corner_radius(10)
                .paint_at(ui, rect);
        }
        ui.add_enabled_ui(!locked && self.busy.is_none(), |ui| {
            ScrollArea::vertical()
                .id_salt("kit")
                .max_height((ui.ctx().content_rect().height() - 315.).max(200.))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        row_title(ui, t, "Logo");
                        ui.checkbox(&mut kit.use_logo, "Show logo");
                        for m in self.lib.media.iter().filter(|m| m.bin == Bin::Graphic) {
                            let title = if m.name().starts_with("brand-") {
                                format!("Logo {}", &m.sha256[..6])
                            } else {
                                m.name().chars().take(24).collect()
                            };
                            if choice(
                                ui,
                                t,
                                &title,
                                kit.logo(&self.lib).is_some_and(|l| l.id == m.id),
                            ) {
                                kit.logo = Some(m.sha256.clone());
                                kit.use_logo = true;
                            }
                        }
                        if ghost(ui, t, "Import logo") {
                            self.bus.pick(Picker::Logo);
                        }
                    });
                    for (title, value, hint) in [
                        ("Title font", &mut kit.font, "Installed font family"),
                        (
                            "Caption font",
                            &mut kit.caption_font,
                            "Installed font family",
                        ),
                        ("Opening", &mut kit.intro, "Use the first line"),
                        ("Ending", &mut kit.outro, "Use the closing line"),
                    ] {
                        ui.horizontal(|ui| {
                            row_title(ui, t, title);
                            ui.add(
                                TextEdit::singleline(value)
                                    .desired_width(ui.available_width() - 15.)
                                    .char_limit(80)
                                    .hint_text(hint),
                            );
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        row_title(ui, t, "Colors");
                        for (name, value) in [
                            ("Text", &mut kit.foreground),
                            ("Base", &mut kit.background),
                            ("Accent", &mut kit.accent),
                        ] {
                            let [r, g, b, _] = color(value, t.accent).to_array();
                            let mut rgb = [r, g, b];
                            ui.label(label(name, 12., t.dim));
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                *value = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                            }
                            ui.add(TextEdit::singleline(value).desired_width(71.).char_limit(7));
                        }
                    });
                    options(
                        ui,
                        t,
                        "Captions",
                        CaptionLook::ALL,
                        &mut kit.captions,
                        CaptionLook::label,
                    );
                    options(
                        ui,
                        t,
                        "Music",
                        MusicMood::ALL,
                        &mut kit.music,
                        MusicMood::label,
                    );
                    ui.horizontal_wrapped(|ui| {
                        row_title(ui, t, "Color look");
                        for &grade in Grade::ALL {
                            if grade == Grade::Imported && kit.lut.is_none() {
                                continue;
                            }
                            if choice(ui, t, grade.label(), kit.grade == grade) {
                                kit.grade = grade;
                            }
                        }
                        if ghost(ui, t, "Import LUT") {
                            self.bus.pick(Picker::Lut);
                        }
                    });
                });
        });
        let valid = kit.validate().is_ok();
        if !valid {
            ui.label(label(
                "Enter a font family and six digits after each #.",
                13.,
                t.warning,
            ));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(valid, |ui| ghost(ui, t, "Save brand kit"))
                .inner
            {
                self.begin_save(SaveAs::Brand);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled_ui(valid, |ui| action(ui, t, "Done")).inner {
                    self.dialog = None;
                }
            });
        });
    }
    fn make_hook(&mut self, index: usize) {
        let Some(hook) = self.creative.hooks.get(index).cloned() else {
            return;
        };
        let Some(p) = self.project.clone() else {
            return;
        };
        if self.busy.is_some()
            || !self.require(&[craft_adapter::App::Video, craft_adapter::App::Motion])
        {
            return;
        }
        self.creative.player.suspend();
        self.start(Busy::Hook, "Rendering a three-second opening");
        let brief = self.brief.clone();
        let queue = self.queue.clone();
        self.bus.do_work(
            "The hook could not render. Check Video and Motion or choose a different opening.",
            move |bus| {
                let lib = Index::open(&p.root)?.load()?;
                let temp = tempfile::tempdir()?;
                let scratch = Project::create(temp.path(), p.settings)?;
                if let Some(key) = &brief.look().lut
                    && brief.look().grade == Grade::Imported
                {
                    render_farm::grade::attach_lut(&scratch, key, &profile())?;
                }
                brief.save(&scratch)?;
                let plan = hook.preview(&lib, &brief)?;
                render_farm::render_one(&scratch, &lib, &plan, true, &queue)?;
                bus.send(Message::Hook(HookPreview { temp, index }));
                Ok(())
            },
        );
    }
    pub fn hook_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let count = self.creative.hooks.len();
        let mut index = self.creative.current_hook.min(count.saturating_sub(1));
        ui.label(label(
            "Choose the first three seconds. Every option uses your own footage.",
            13.,
            t.muted,
        ));
        if count == 0 {
            ui.label(label(
                "Add a clip with at least three seconds of picture to try an opening.",
                14.,
                t.warning,
            ));
        } else {
            ui.horizontal_wrapped(|ui| {
                for i in 0..count {
                    if choice(ui, t, &(i + 1).to_string(), i == index) {
                        index = i;
                    }
                }
            });
            if index != self.creative.current_hook {
                self.creative.player.suspend();
                self.creative.current_hook = index;
            }
            let hook = self.creative.hooks[index].clone();
            let mut render = false;
            let preview = self.creative.preview.as_ref().filter(|p| p.index == index);
            ui.horizontal_top(|ui| {
                let (rect, click) = ui.allocate_exact_size(vec2(298., 168.), Sense::click());
                ui.painter().rect_filled(rect, 18, egui::Color32::BLACK);
                let player = &mut self.creative.player;
                if let Some(video) = preview {
                    player.update(3.);
                    player.request(
                        &self.bus,
                        0,
                        index,
                        video.temp.path().join("renders/previews/v1.mp4"),
                        3.,
                    );
                    if let Some(tex) = &player.frames[0] {
                        image(ui, tex, rect, 18);
                    }
                    if player.playing {
                        ui.ctx().request_repaint();
                    }
                    if click.clicked() {
                        player.playing = !player.playing;
                    }
                } else if let Some(tex) = self.pictures.get(&hook.media_id) {
                    image(ui, tex, rect, 18);
                }
                ui.add_space(5.);
                ui.vertical(|ui| {
                    ui.label(heading(&hook.title, 17., t.text));
                    ui.label(label(&hook.reason, 13., t.muted));
                    if let Some(m) = self.lib.by_id(&hook.media_id) {
                        ui.label(label(
                            format!("{}  ·  {:.2} s", m.name(), hook.in_s),
                            12.,
                            t.dim,
                        ));
                    }
                    if self.busy == Some(Busy::Hook) {
                        ui.spinner();
                    } else if preview.is_some() {
                        if button(
                            ui,
                            t,
                            if player.playing {
                                "Pause hook"
                            } else {
                                "Play hook"
                            },
                            Some(if player.playing {
                                Icon::Pause
                            } else {
                                Icon::Play
                            }),
                            Kind::Secondary,
                        )
                        .clicked()
                        {
                            player.playing = !player.playing;
                        }
                    } else if button(ui, t, "Preview hook", Some(Icon::Play), Kind::Secondary)
                        .clicked()
                    {
                        render = true;
                    }
                });
            });
            if render {
                self.make_hook(index);
            }
            if let Some(loss) = self.creative.drops.first() {
                let guidance = if loss.at_s <= 3. {
                    "Try the most visual opening first."
                } else {
                    "Introduce the result before that point."
                };
                ui.label(label(
                    format!(
                        "Your largest drop was {:.0}% at {:.1} s. {guidance}",
                        loss.lost_fraction * 100.,
                        loss.at_s
                    ),
                    13.,
                    t.strong,
                ));
            }
            if ghost(ui, t, "Import my retention CSV") {
                self.bus.pick(Picker::Analytics);
            }
            ui.horizontal(|ui| {
                if ghost(ui, t, "Let Studio choose") {
                    self.brief.hook = None;
                    self.dialog = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, t, "Use this opening") {
                        self.brief.hook = Some(hook);
                        self.brief.hook_line = None;
                        self.dialog = None;
                    }
                });
            });
        }
    }
}
fn color(value: &str, default: egui::Color32) -> egui::Color32 {
    if value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        rgb(value)
    } else {
        default
    }
}
