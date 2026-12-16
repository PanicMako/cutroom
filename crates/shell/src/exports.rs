//! Browse only movies declared in this project's delivery report. Switching
//! cuts drops the old receiver, so a late probe can't overwrite a newer choice.
use crate::{
    app::{Dialog, Studio},
    player::Player,
    worker::Bus,
    workspace::timecode,
};
use egui::{Align, Color32, Layout, Rect, ScrollArea, Sense, Ui, vec2};
use planner::Aspect;
use project::Project;
use render_farm::{MediaPack, publishing::Copy as Post};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use ui_kit::*;

const FORMATS: [(Aspect, &str); 4] = [
    (Aspect::Wide, "Landscape"),
    (Aspect::Portrait, "Portrait"),
    (Aspect::Square, "Square"),
    (Aspect::Feed, "Feed"),
];

struct Cut {
    number: usize,
    title: &'static str,
    movies: Vec<(Aspect, PathBuf)>,
    metadata: Option<PathBuf>,
}
impl Cut {
    fn from_pack(pack: &MediaPack, id: &str, title: &'static str, main: Aspect) -> Option<Self> {
        let number = (1..=10).find(|n| id == format!("v{n}"))?;
        let dir = Path::new("renders/final");
        let filename = format!("{id}.mp4");
        let matches =
            |o: &render_farm::Output, path: &Path| o.id == id && !o.preview && o.movie == path;
        let primary = dir.join(&filename);
        if !pack.masters.iter().any(|o| matches(o, &primary)) {
            return None;
        }
        let mut movies = vec![(main, primary)];
        for (aspect, _) in FORMATS {
            let path = dir.join(aspect.slug()).join(&filename);
            if aspect != main && pack.alternate_aspects.iter().any(|o| matches(o, &path)) {
                movies.push((aspect, path));
            }
        }
        let metadata = dir.join("publish").join(id).join("metadata.json");
        Some(Self {
            number,
            title,
            movies,
            metadata: pack.metadata.contains(&metadata).then_some(metadata),
        })
    }
}
#[derive(Default)]
struct Delivery {
    post: Option<Post>,
    movie: Option<(PathBuf, media_brain::Probe)>,
    folder: Option<PathBuf>,
}
impl Delivery {
    fn read(project: &Project, movie: &Path, metadata: Option<&Path>) -> Self {
        let post = metadata.and_then(|path| {
            let file = project.scoped(path).ok()?;
            let info = fs::metadata(&file).ok()?;
            if !info.is_file() || info.len() > 256 * 1024 {
                return None;
            }
            serde_json::from_slice(&fs::read(file).ok()?).ok()
        });
        let movie = project.scoped(movie).ok().and_then(|path| {
            if !path.is_file() {
                return None;
            }
            let info = media_brain::probe(&path).ok()?;
            (info.video_codec.is_some() && info.duration > 0.).then_some((path, info))
        });
        let folder = project
            .scoped(Path::new("renders/final"))
            .ok()
            .filter(|p| p.is_dir());
        Self {
            post,
            movie,
            folder,
        }
    }
}

pub struct Viewer {
    cuts: Vec<Cut>,
    active: usize,
    format: usize,
    pending: Option<Receiver<Delivery>>,
    delivery: Delivery,
    pub player: Player,
    pub screen: Option<Rect>,
    pub ruler: Option<Rect>,
    copied: bool,
}
impl Viewer {
    fn load(&mut self, project: &Project, bus: &Bus, keep_position: bool) {
        let current = &self.cuts[self.active];
        let path = current.movies[self.format].1.clone();
        let metadata = current.metadata.clone();
        let project = project.clone();
        let ctx = bus.ctx.clone();
        let (send, receive) = mpsc::channel();
        self.pending = Some(receive);
        self.delivery = Delivery::default();
        self.copied = false;
        let time = self.player.time;
        self.player.reset();
        if keep_position {
            self.player.seek(time);
        }
        std::thread::spawn(move || {
            let item = Delivery::read(&project, &path, metadata.as_deref());
            if send.send(item).is_ok() {
                ctx.request_repaint();
            }
        });
    }
    fn selector(&mut self, ui: &mut Ui, t: Palette, project: &Project, bus: &Bus) {
        let old = self.active;
        let original = self.cuts[old].movies[self.format].0;
        ui.horizontal_wrapped(|ui| {
            for (i, cut) in self.cuts.iter().enumerate() {
                if choice(ui, t, &format!("Cut {}", cut.number), i == self.active) {
                    self.active = i;
                }
            }
        });
        let current = &self.cuts[self.active];
        if self.active != old {
            self.format = current
                .movies
                .iter()
                .position(|(format, _)| *format == original)
                .unwrap_or(0);
        }
        ui.horizontal(|ui| {
            ui.label(heading(current.title, 16., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (aspect, name) in FORMATS.into_iter().rev() {
                    if let Some(n) = current.movies.iter().position(|(a, _)| *a == aspect)
                        && choice(ui, t, name, self.format == n)
                    {
                        self.format = n;
                    }
                }
            });
        });
        if old != self.active || current.movies[self.format].0 != original {
            self.load(project, bus, old == self.active);
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(item) => {
                    self.delivery = item;
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }
    fn watch(&mut self, ui: &mut Ui, t: Palette, bus: &Bus) {
        let w = ui.available_width();
        let (r, click) = ui.allocate_exact_size(vec2(w, w * 9. / 16.), Sense::click());
        self.screen = Some(r);
        self.ruler = None;
        ui.painter().rect_filled(r, 18, Color32::BLACK);
        let Some((path, info)) = &self.delivery.movie else {
            let text = if self.pending.is_some() {
                "Opening movie…"
            } else {
                "Movie unavailable. Restore the file or export again."
            };
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                regular(13.),
                Color32::LIGHT_GRAY,
            );
            return;
        };
        let player = &mut self.player;
        let total = info.duration;
        player.update(total);
        player.time = player.time.min(total);
        player.request(bus, 0, self.active * 4 + self.format, path.clone(), total);
        if let Some(tex) = &player.frames[0] {
            image(ui, tex, r, 18);
        }
        click.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Play or pause the finished cut")
        });
        if click.clicked()
            || (ui.ctx().input(|i| i.key_pressed(egui::Key::Space))
                && !ui.ctx().egui_wants_keyboard_input()
                && !click.has_focus())
        {
            player.playing = !player.playing;
        }
        click
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Play or pause");
        ui.horizontal(|ui| {
            if button(
                ui,
                t,
                if player.playing { "Pause" } else { "Play" },
                Some(if player.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                }),
                Kind::Primary,
            )
            .clicked()
            {
                player.playing = !player.playing;
            }
            ui.label(label(
                format!("{}  /  {}", timecode(player.time), timecode(total)),
                12.,
                t.text,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ghost(ui, t, if player.muted { "Unmute" } else { "Mute" }) {
                    player.muted = !player.muted;
                }
                ui.label(label(
                    format!("{} × {}", info.width, info.height),
                    12.,
                    t.muted,
                ));
            });
        });
        let mut time = player.time;
        ui.spacing_mut().slider_width = w;
        let slider = ui
            .add(
                egui::Slider::new(&mut time, 0.0..=total)
                    .show_value(false)
                    .smart_aim(false),
            )
            .accessible_name("Finished cut playhead in seconds");
        self.ruler = Some(slider.rect);
        if slider.changed() {
            player.seek(time);
        }
        if player.playing {
            ui.ctx().request_repaint();
        }
    }
    fn post(&mut self, ui: &mut Ui, t: Palette) {
        let Some(post) = &self.delivery.post else {
            if self.pending.is_some() {
                ui.spinner();
            } else {
                ui.label(label(
                    "No posting text found. Export the project again to recreate it.",
                    13.,
                    t.muted,
                ));
            }
            return;
        };
        ui.horizontal(|ui| {
            ui.label(heading("Publishing copy", 14., t.text));
            pill(ui, &post.platform, t.strong);
        });
        ScrollArea::vertical()
            .id_salt(("post", self.active))
            .max_height(260.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(heading(&post.title, 16., t.text));
                ui.label(label(&post.description, 13., t.muted));
                ui.label(label(post.hashtags.join(" "), 12.5, t.strong));
                line(ui, t);
                ui.label(heading("Chapters", 13., t.text));
                let active = post
                    .chapters
                    .iter()
                    .rposition(|chapter| chapter.start_s <= self.player.time);
                for (i, chapter) in post.chapters.iter().enumerate() {
                    let text = format!("{}    {}", timecode(chapter.start_s), chapter.title);
                    if ui
                        .add(
                            egui::Button::new(label(
                                text,
                                12.5,
                                if active == Some(i) { t.strong } else { t.muted },
                            ))
                            .frame(false)
                            .wrap(),
                        )
                        .on_hover_text("Jump to this chapter")
                        .clicked()
                    {
                        self.player.seek(chapter.start_s);
                        ui.ctx().request_repaint();
                    }
                }
            });
    }
}
impl Studio {
    pub fn show_exports(&mut self) {
        let (Some(project), Some(report)) = (&self.project, &self.report) else {
            return;
        };
        let cuts = self
            .plans
            .iter()
            .filter_map(|p| {
                Cut::from_pack(&report.pack, &p.id, p.strategy.title(), p.target.aspect)
            })
            .collect::<Vec<_>>();
        if cuts.is_empty() {
            self.error = Some(
                "No finished movies were listed. Refresh the previews and export again.".into(),
            );
            return;
        }
        let active = cuts
            .iter()
            .position(|c| {
                self.plans
                    .get(self.selected)
                    .is_some_and(|p| p.id == format!("v{}", c.number))
            })
            .unwrap_or(0);
        let mut viewer = Viewer {
            cuts,
            active,
            format: 0,
            pending: None,
            delivery: Delivery::default(),
            player: Player::default(),
            screen: None,
            ruler: None,
            copied: false,
        };
        viewer.load(project, &self.bus, false);
        self.exports = Some(viewer);
        self.dialog = Some(Dialog::Exports);
    }
    pub fn exports_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let (Some(viewer), Some(project)) = (&mut self.exports, &self.project) else {
            return;
        };
        viewer.selector(ui, t, project, &self.bus);
        ui.add_space(4.);
        let mut reveal = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(460.);
                viewer.watch(ui, t, &self.bus);
            });
            ui.add_space(6.);
            card(t, 13).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    viewer.post(ui, t);
                });
            });
        });
        line(ui, t);
        ui.horizontal(|ui| {
            if let Some(dir) = &viewer.delivery.folder
                && button(ui, t, "Show folder", Some(Icon::Folder), Kind::Secondary).clicked()
            {
                reveal = Some(dir.clone());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Done") {
                    self.dialog = None;
                }
                if let Some(post) = &viewer.delivery.post
                    && button(
                        ui,
                        t,
                        if viewer.copied { "Copied" } else { "Copy post" },
                        Some(if viewer.copied {
                            Icon::Check
                        } else {
                            Icon::File
                        }),
                        Kind::Secondary,
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(post.post());
                    viewer.copied = true;
                }
            });
        });
        if let Some(dir) = reveal {
            self.reveal(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_farm::Output;

    #[test]
    fn accept_only_listed_masters_under_the_expected_names() {
        let output = |movie: &str| Output {
            id: "v1".into(),
            preview: false,
            movie: movie.into(),
            film: Default::default(),
            srt: Default::default(),
            plan: Default::default(),
        };
        let mut pack = MediaPack {
            masters: vec![output("renders/final/v1.mp4")],
            alternate_aspects: vec![
                output("renders/final/9x16/v1.mp4"),
                output("renders/final/1x1/../../elsewhere/v1.mp4"),
                output("renders/final/4x5/v2.mp4"),
            ],
            metadata: vec!["renders/final/publish/v2/metadata.json".into()],
            previews: vec![],
            thumbnails: vec![],
            full: true,
        };
        let cut = Cut::from_pack(&pack, "v1", "Test", Aspect::Wide).unwrap();
        assert!(cut.metadata.is_none());
        assert_eq!(cut.movies.len(), 2);
        assert_eq!(cut.movies[1].0, Aspect::Portrait);
        for name in ["v0", "v01", "v2", "v11", "v1/../../v1"] {
            assert!(Cut::from_pack(&pack, name, "Test", Aspect::Wide).is_none());
        }
        pack.masters[0].preview = true;
        assert!(Cut::from_pack(&pack, "v1", "Test", Aspect::Wide).is_none());
    }
    #[test]
    fn missing_movie_does_not_hide_the_post_and_clipboard_matches_the_saved_file()
    -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let project = Project::create(dir.path(), Default::default())?;
        let post = Post {
            title: "नया सफर".into(),
            description: "An opening".into(),
            hashtags: vec!["#सफर".into()],
            chapters: vec![render_farm::publishing::Chapter {
                start_s: 0.,
                title: "Start".into(),
            }],
            platform: "YouTube".into(),
        };
        let metadata = post.save(&project, "v1")?;
        let movie = Path::new("renders/final/v1.mp4");
        let read = Delivery::read(&project, movie, Some(&metadata));
        assert!(read.movie.is_none() && read.folder.is_some());
        assert_eq!(
            read.post.unwrap().post(),
            fs::read_to_string(project.scoped(&metadata.with_file_name("post.txt"))?)?
        );
        assert!(
            Delivery::read(&project, movie, Some(Path::new("../metadata.json")))
                .post
                .is_none()
        );
        fs::write(project.scoped(&metadata)?, b"invalid")?;
        assert!(
            Delivery::read(&project, movie, Some(&metadata))
                .post
                .is_none()
        );
        Ok(())
    }
}
