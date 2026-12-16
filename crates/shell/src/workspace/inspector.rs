use super::*;
use planner::{Beat, Clip, Graphic, Music, Reframe, Sfx, SoundKind, Track, Transition};

#[derive(Debug, Clone, Copy, Default, Hash, PartialEq, Eq)]
pub(super) enum VideoTool {
    #[default]
    Scene,
    Picture,
    Trim,
}

impl VideoTool {
    pub(super) fn tabs(&mut self, ui: &mut Ui, t: Palette) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (tool, title) in [
                (Self::Scene, "Scene"),
                (Self::Picture, "Picture"),
                (Self::Trim, "Trim"),
            ] {
                if choice(ui, t, title, *self == tool) {
                    *self = tool;
                }
            }
        });
    }
}

/// Ripple both picture and sound together. Timestamps inside a beat are
/// local. Retain the selected interval and rebase every dependent layer.
fn trim(plan: &mut EditPlan, index: usize, start: f64, end: f64) {
    let at = plan.timeline().nth(index).unwrap().0;
    let beat = &mut plan.beats[index];
    let frame = 1. / plan.target.fps;
    if start < 0. || end > beat.duration_s || end - start < frame - 1e-7 {
        return;
    }
    let length = (end - start).max(frame);
    let adjust = |begin: f64, finish: f64| {
        let a = begin.max(start);
        let b = finish.min(end);
        (b - a > 1e-6).then_some((a - start, b - start))
    };
    beat.clips.retain_mut(|clip| {
        let Some((a, b)) = adjust(clip.offset_s, clip.end()) else {
            return false;
        };
        clip.in_s += (a + start - clip.offset_s) * clip.speed;
        clip.out_s = clip.in_s + (b - a) * clip.speed;
        clip.offset_s = a;
        true
    });
    beat.cues.retain_mut(|cue| {
        let Some((a, b)) = adjust(cue.at_s, cue.end_s) else {
            return false;
        };
        (cue.at_s, cue.end_s) = (a, b);
        true
    });
    beat.motion_graphics.retain_mut(|graphic| {
        let Some((a, b)) = adjust(graphic.at_s, graphic.at_s + graphic.duration_s) else {
            return false;
        };
        graphic.at_s = a;
        graphic.duration_s = b - a;
        graphic.duration_s >= frame - 1e-6
    });
    beat.sfx.retain_mut(|fx| {
        fx.at_s -= start;
        (0. ..length).contains(&fx.at_s)
    });
    let removed = beat.duration_s - length;
    beat.duration_s = length;
    plan.target.duration_s = plan.duration();
    for time in &mut plan.thumbnail_frames_s {
        if *time >= at {
            *time = if *time >= at + end {
                (*time - removed).max(at + length)
            } else {
                (*time - start).max(at)
            };
            *time = time.min((plan.target.duration_s - frame).max(0.));
        }
    }
}

pub(super) fn slider(
    ui: &mut Ui,
    t: Palette,
    title: &str,
    v: &mut f64,
    bounds: std::ops::RangeInclusive<f64>,
    suffix: &str,
) -> bool {
    let prior = *v;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.spacing_mut().button_padding.x = 5.;
        let width = ui.available_width();
        let label_width = if width >= 244. { 83. } else { 65. };
        let caption = ui.add_sized(
            [label_width, 28.],
            egui::Label::new(label(title, 12., t.muted))
                .halign(Align::Min)
                .wrap(),
        );
        // Reserve enough space for the sign, two decimals and unit. A field
        // growing as the slider moves would also shove the footer off screen.
        let value_width = 84.;
        ui.spacing_mut().slider_width =
            (ui.available_width() - ui.spacing().item_spacing.x - value_width).max(32.);
        ui.add(
            egui::Slider::new(v, bounds.clone())
                .show_value(false)
                .max_decimals(2)
                .clamping(egui::SliderClamping::Edits),
        )
        .labelled_by(caption.id);
        let speed = (*bounds.end() - *bounds.start()) / 300.;
        ui.add(
            egui::DragValue::new(v)
                .min_size(vec2(value_width, 28.))
                .clip_text(true)
                .max_decimals(if suffix == " px" { 0 } else { 2 })
                .speed(speed)
                .suffix(suffix)
                .range(bounds)
                .clamp_existing_to_range(false),
        )
        .labelled_by(caption.id)
        .on_hover_text("Drag to adjust or click to type a value");
    });
    *v != prior
}

impl Studio {
    pub(super) fn inspect_cut(&mut self, ui: &mut Ui, plan: &mut EditPlan, index: usize) {
        match self.persona {
            1 => self.shot_tools(ui, plan, index),
            2 => self.graphics_tools(ui, plan, index),
            4 => self.audio_tools(ui, plan, index),
            _ => {}
        }
    }
    fn shot_tools(&mut self, ui: &mut Ui, plan: &mut EditPlan, i: usize) {
        let t = self.t;
        let start = plan.timeline().nth(i).unwrap().0;
        let local = self.player.time - start;
        if self.workspace.video_tool == VideoTool::Trim {
            self.trim_tools(ui, plan, i, start, local);
            return;
        }
        let count = plan.beats.len();
        let beat = &mut plan.beats[i];
        let span = beat.duration_s;
        if self.workspace.video_tool == VideoTool::Picture {
            if let Some(clip) = beat
                .clips
                .iter_mut()
                .find(|c| c.picture() && local >= c.offset_s && local < c.end())
            {
                self.clip_tools(ui, clip);
            } else {
                ui.label(label(
                    "Move the playhead onto a picture to edit its framing.",
                    13.,
                    t.muted,
                ));
            }
            return;
        }
        let mut move_to = None;
        ui.horizontal_wrapped(|ui| {
            for (name, next, icon) in [
                ("Earlier", i.checked_sub(1), Icon::Back),
                ("Later", (i + 1 < count).then_some(i + 1), Icon::Arrow),
            ] {
                if ui
                    .add_enabled_ui(next.is_some(), |ui| {
                        button(ui, t, name, Some(icon), Kind::Chip)
                    })
                    .inner
                    .clicked()
                {
                    move_to = next;
                }
            }
        });
        if let Some(next) = move_to {
            plan.beats.swap(i, next);
            self.player.playing = false;
            self.player
                .seek(plan.timeline().nth(next).unwrap().0 + local);
            return;
        }
        ui.label(heading("Captions", 13., t.text));
        if beat.cues.is_empty() {
            if choice(ui, t, "Add caption", false) {
                beat.cues.push(planner::Caption {
                    at_s: 0.,
                    end_s: span,
                    text: "New caption".into(),
                });
                beat.captions = true;
            }
        } else {
            for (cue_index, cue) in beat.cues.iter_mut().enumerate() {
                let field = egui::TextEdit::singleline(&mut cue.text)
                    .id_salt(("caption", i, cue_index))
                    .desired_width(f32::INFINITY)
                    .char_limit(250)
                    .hint_text("Caption text");
                let r = ui.add(field);
                if r.gained_focus() {
                    self.player.playing = false;
                    self.player.seek(start + cue.at_s);
                }
                if cue.text.trim().is_empty() {
                    ui.label(label("Enter caption text before applying.", 12., t.warning));
                }
            }
            ui.checkbox(&mut beat.captions, "Show captions");
        }
        if ui.available_height() > 52. {
            line(ui, t);
            ui.label(label(
                format!(
                    "{}   –   {}    ·    {:.2} s",
                    timecode(start),
                    timecode(start + span),
                    span
                ),
                12.,
                t.dim,
            ));
        }
    }
    fn trim_tools(&mut self, ui: &mut Ui, plan: &mut EditPlan, i: usize, start: f64, local: f64) {
        let t = self.t;
        let fps = plan.target.fps;
        let span = plan.beats[i].duration_s;
        ui.label(heading("Trim to playhead", 13., t.text));
        let position = ((local * fps).round() / fps).clamp(0., span);
        ui.label(label(
            format!(
                "{}    ·    {:.2} s into scene",
                timecode(start + position),
                position
            ),
            12.,
            t.strong,
        ));
        let can_trim = position >= 1. / fps - 1e-7 && span - position >= 1. / fps - 1e-7;
        ui.add_enabled_ui(can_trim, |ui| {
            ui.horizontal_wrapped(|ui| {
                if choice(ui, t, "Trim start", false) {
                    trim(plan, i, position, span);
                    self.player.playing = false;
                    self.player.seek(start);
                }
                if choice(ui, t, "Trim end", false) {
                    trim(plan, i, 0., position);
                    self.player.playing = false;
                    self.player.seek((start + position - 1. / fps).max(start));
                }
            });
        });
        ui.label(label(
            if can_trim {
                "Trim start removes everything before the playhead in this scene. Trim end removes everything after it."
            } else {
                "Move the playhead inside the scene. Keep at least one frame on each side."
            },
            12.,
            t.dim,
        ));
    }
    fn clip_tools(&self, ui: &mut Ui, clip: &mut Clip) {
        let t = self.t;
        ui.label(heading("Picture source", 13., t.text));
        let span = clip.out_s - clip.in_s;
        let name = self
            .lib
            .by_id(&clip.media_id)
            .map_or("Choose a clip", |m| m.name());
        egui::ComboBox::from_id_salt("source")
            .width(ui.available_width())
            .selected_text(name)
            .truncate()
            .show_ui(ui, |ui| {
                for m in self.lib.media.iter().filter(|m| {
                    planner::playable(m) && (m.probe.fps == 0. || m.probe.duration >= span)
                }) {
                    if ui
                        .selectable_label(clip.media_id == m.id, m.name())
                        .clicked()
                        && clip.media_id != m.id
                    {
                        clip.media_id = m.id.clone();
                        clip.in_s = 0.;
                        clip.out_s = span;
                        clip.track = if m.bin == media_brain::Bin::TalkingHead {
                            Track::ARoll
                        } else {
                            Track::BRoll
                        };
                        clip.reframe = if m.bin == media_brain::Bin::ScreenRecording {
                            Reframe::FollowCursor
                        } else {
                            Reframe::TrackSubject
                        };
                    }
                }
            });
        if let Some(m) = self.lib.by_id(&clip.media_id)
            && m.probe.duration > span + 0.01
            && slider(
                ui,
                t,
                "Source in",
                &mut clip.in_s,
                0. ..=(m.probe.duration - span),
                " s",
            )
        {
            clip.out_s = clip.in_s + span;
        }
        slider(ui, t, "Zoom", &mut clip.punch_in, 1. ..=2.5, "×");
        ui.horizontal_wrapped(|ui| {
            for (name, value) in [("Cut", Transition::Cut), ("Dissolve", Transition::Dissolve)] {
                if choice(ui, t, name, clip.transition_in == value) {
                    clip.transition_in = value;
                }
            }
        });
        ui.label(label(
            "A picture change keeps the original dialogue and timing.",
            12.,
            t.dim,
        ));
    }
    fn graphics_tools(&mut self, ui: &mut Ui, plan: &mut EditPlan, index: usize) {
        let t = self.t;
        let start = plan.timeline().nth(index).unwrap().0;
        let frame = 1. / plan.target.fps;
        let beat = &mut plan.beats[index];
        let mut remove = None;
        for (i, g) in beat.motion_graphics.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.label(heading("On-screen text", 13., t.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glyph(ui, t, Icon::Close, "Remove this graphic") {
                            remove = Some(i);
                        }
                    });
                });
                let text = ui.add(
                    egui::TextEdit::multiline(&mut g.text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .char_limit(240)
                        .hint_text("Title text"),
                );
                if text.gained_focus() {
                    self.player.playing = false;
                    self.player.seek(start + g.at_s);
                }
                if g.text.trim().is_empty() {
                    ui.label(label("Give this title some text.", 12., t.warning));
                }
                ui.horizontal_wrapped(|ui| {
                    for (name, kind) in [
                        ("Title", GraphicKind::Title),
                        ("Lower third", GraphicKind::LowerThird),
                        ("Callout", GraphicKind::Callout),
                        ("Card", GraphicKind::MissingShotCard),
                    ] {
                        if choice(ui, t, name, g.kind == kind) {
                            g.kind = kind;
                        }
                    }
                });
                if beat.duration_s > frame {
                    if slider(
                        ui,
                        t,
                        "Start in scene",
                        &mut g.at_s,
                        0. ..=(beat.duration_s - frame),
                        " s",
                    ) {
                        g.duration_s = g.duration_s.min(beat.duration_s - g.at_s);
                    }
                    slider(
                        ui,
                        t,
                        "Duration",
                        &mut g.duration_s,
                        frame..=(beat.duration_s - g.at_s).max(frame),
                        " s",
                    );
                }
                line(ui, t);
            });
        }
        if let Some(i) = remove {
            beat.motion_graphics.remove(i);
        }
        if beat.motion_graphics.is_empty() {
            ui.label(label("Add an editable title or callout to this scene. Pick another shot below to change where it appears.",13.,t.muted));
        }
        if button(ui, t, "Add title", Some(Icon::Plus), Kind::Secondary).clicked() {
            beat.motion_graphics.push(Graphic {
                kind: GraphicKind::Title,
                text: "New title".into(),
                at_s: 0.,
                duration_s: beat.duration_s.min(2.),
            });
        }
    }
    fn audio_tools(&self, ui: &mut Ui, plan: &mut EditPlan, index: usize) {
        let t = self.t;
        let at = plan.timeline().nth(index).unwrap().0;
        let beat = &mut plan.beats[index];
        if let Some(clip) = beat.clips.iter_mut().find(|c| c.track == Track::Voice) {
            slider(ui, t, "Dialogue", &mut clip.gain_db, -36. ..=12., " dB");
        } else {
            ui.label(label("This scene has no dialogue.", 12., t.dim));
        }
        let track = plan
            .music
            .as_ref()
            .and_then(|music| self.lib.by_id(&music.media_id));
        egui::ComboBox::from_id_salt("track")
            .width(ui.available_width())
            .selected_text(track.map_or("No soundtrack", |m| m.name()))
            .truncate()
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(plan.music.is_none(), "No soundtrack")
                    .clicked()
                {
                    plan.music = None;
                }
                for m in self.lib.media.iter().filter(|m| {
                    planner::editable(m) && m.probe.channels > 0 && m.probe.duration > 0.
                }) {
                    if ui
                        .selectable_label(track.is_some_and(|old| old.id == m.id), m.name())
                        .clicked()
                    {
                        plan.music = Some(Music {
                            media_id: m.id.clone(),
                            in_s: 0.,
                            gain_db: -15.,
                            beat_sync: false,
                            duck_db: -12.,
                        });
                    }
                }
            });
        if let Some(music) = plan.music.as_mut() {
            slider(ui, t, "Music", &mut music.gain_db, -48. ..=6., " dB");
            slider(ui, t, "Under speech", &mut music.duck_db, -30. ..=0., " dB");
        }
        line(ui, t);
        ui.label(heading("Add sound at playhead", 13., t.text));
        ui.horizontal_wrapped(|ui| {
            for (title, kind) in [
                ("Click", SoundKind::Click),
                ("Chime", SoundKind::Chime),
                ("Whoosh", SoundKind::Whoosh),
            ] {
                if choice(ui, t, title, false) {
                    beat.sfx.push(Sfx {
                        kind,
                        at_s: (self.player.time - at).clamp(0., (beat.duration_s - 0.001).max(0.)),
                        gain_db: -12.,
                    });
                }
            }
        });
        effects(ui, t, beat);
    }
}

fn effects(ui: &mut Ui, t: Palette, beat: &mut Beat) {
    let mut remove = None;
    for (i, fx) in beat.sfx.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.label(label(
                    format!("{:?}  ·  {:.2} s", fx.kind, fx.at_s),
                    12.5,
                    t.muted,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glyph(ui, t, Icon::Close, "Remove this effect") {
                        remove = Some(i);
                    }
                    ui.add(
                        egui::DragValue::new(&mut fx.gain_db)
                            .range(-96. ..=12.)
                            .suffix(" dB"),
                    );
                });
            });
        });
    }
    if let Some(i) = remove {
        beat.sfx.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use planner::{Aspect, Caption, Role, Strategy, Target};

    #[test]
    fn negative_gains_and_long_times_fit_the_inspector_without_shifting_the_footer() {
        let ctx = egui::Context::default();
        let theme = Palette::new(false);
        ui_kit::fonts(&ctx);
        theme.apply(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for width in [199., 209., 243., 244., 277., 302.] {
                let mut inner = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(pos2(0., 0.), vec2(width, 320.))),
                );
                for (name, value, bounds, suffix) in [
                    ("Under speech", -12.0, -30. ..=0., " dB"),
                    ("Music", -47.85, -48. ..=6., " dB"),
                    ("Source in", 3599.99, 0. ..=7200., " s"),
                    ("Width", 1280., 0. ..=1920., " px"),
                ] {
                    let mut current = value;
                    assert!(!slider(
                        &mut inner,
                        theme,
                        name,
                        &mut current,
                        bounds,
                        suffix
                    ));
                    let used = inner.min_rect().width();
                    assert!(used <= width + 0.5, "{name} used {used} of {width}");
                }
            }
        });
        output.textures_delta.clear();
    }

    fn cut() -> EditPlan {
        let clip = |track, offset_s, speed, in_s, out_s| Clip {
            media_id: "take".into(),
            in_s,
            out_s,
            offset_s,
            track,
            speed,
            reframe: Reframe::None,
            punch_in: 1.,
            transition_in: Transition::Cut,
            gain_db: 0.,
        };
        let beat = Beat {
            role: Role::Demo,
            script_line: None,
            duration_s: 4.,
            clips: vec![
                clip(Track::ARoll, 0., 2., 3., 6.),
                clip(Track::BRoll, 1.5, 1., 1., 3.5),
                clip(Track::Voice, 0.5, 1., 5., 8.),
                clip(Track::Overlay, 3., 1., 8., 9.),
            ],
            captions: true,
            cues: [(0., 0.8), (0.8, 2.25), (2.5, 3.5)]
                .into_iter()
                .map(|(at_s, end_s)| Caption {
                    at_s,
                    end_s,
                    text: "Demo".into(),
                })
                .collect(),
            motion_graphics: vec![Graphic {
                kind: GraphicKind::Title,
                text: "Title".into(),
                at_s: 0.5,
                duration_s: 1.,
            }],
            sfx: [0., 1., 2., 3.]
                .into_iter()
                .map(|at_s| Sfx {
                    kind: SoundKind::Click,
                    at_s,
                    gain_db: -6.,
                })
                .collect(),
        };
        EditPlan {
            id: "v1".into(),
            strategy: Strategy::Custom,
            rationale: "Test cutting.".into(),
            target: Target {
                aspect: Aspect::Wide,
                duration_s: 12.,
                fps: 24.,
                loudness_lufs: -14.,
                style_card: None,
                style_strength: 0.,
                median_shot_s: None,
            },
            beats: vec![beat; 3],
            flagged_lines: Vec::new(),
            music: None,
            thumbnail_frames_s: vec![1., 6., 11.],
        }
    }
    #[test]
    fn ripple_trim_rebases_every_layer_and_respects_clip_speed() {
        let mut plan = cut();
        let original = plan.clone();
        trim(&mut plan, 1, 1., 3.);
        assert_eq!(plan.duration(), 10.);
        assert_eq!(plan.target.duration_s, plan.duration());
        assert_eq!(plan.beats[0], original.beats[0]);
        assert_eq!(plan.beats[2], original.beats[2]);
        let b = &plan.beats[1];
        assert_eq!(b.clips.len(), 3);
        assert_eq!(
            b.clips
                .iter()
                .map(|c| (c.offset_s, c.in_s, c.out_s))
                .collect::<Vec<_>>(),
            [(0., 5., 6.), (0.5, 1., 2.5), (0., 5.5, 7.5)]
        );
        assert_eq!(
            b.cues.iter().map(|c| (c.at_s, c.end_s)).collect::<Vec<_>>(),
            [(0., 1.25), (1.5, 2.)]
        );
        assert_eq!(
            (b.motion_graphics[0].at_s, b.motion_graphics[0].duration_s),
            (0., 0.5)
        );
        assert_eq!(b.sfx.iter().map(|s| s.at_s).collect::<Vec<_>>(), [0., 1.]);
        assert_eq!(plan.thumbnail_frames_s, [1., 5., 9.]);
    }
    #[test]
    fn invalid_trim_does_not_change_decisions_or_durations() {
        let original = cut();
        for (a, b) in [(-0.5, 2.), (1., 5.), (1., 1.01), (2., 1.)] {
            let mut plan = original.clone();
            trim(&mut plan, 0, a, b);
            assert_eq!(original, plan);
        }
    }
}
