use crate::App;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::path::Path;

/// Stable editing vocabulary. Seconds and decibels throughout. IDs come from the
/// active session, never from serialized editor internals.
#[derive(Clone, Copy, Debug)]
pub struct Placement<'a> {
    pub item: u64,
    pub track: &'a str,
    pub audio_track: &'a str,
    pub at: f64,
    pub source_in: f64,
    pub duration: f64,
    pub audio: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Delivery<'a> {
    pub path: &'a Path,
    pub width: u32,
    pub height: u32,
    pub lufs: f64,
    pub captions: bool,
}
#[derive(Clone, Copy, Debug)]
pub enum Transform {
    Position(f64, f64),
    Scale(f64),
}

#[derive(Clone, Copy, Debug)]
pub enum Intent<'a> {
    Canvas {
        width: u32,
        height: u32,
    },
    Shape {
        oval: bool,
        bounds: [f64; 4],
        radius: f64,
        fill: &'a str,
    },
    Artwork(&'a Path),
    ArtworkPng(&'a Path),
    AnimationKey(u32),
    GoToFrame(u32),
    SelectAll,
    Translate(f64, f64),
    Tween {
        smooth: bool,
    },
    DrawFrame {
        frame: u32,
        path: &'a Path,
    },
    DrawFrames(&'a Path),
    Commands,
    New(&'a str),
    Open(&'a Path),
    Save(&'a Path),
    Inspect,
    Import(&'a Path),
    MediaStatus,
    Sequence {
        name: &'a str,
        width: u32,
        height: u32,
        fps: f64,
    },
    Timeline,
    ActivateSequence(u64),
    Insert(Placement<'a>),
    Trim {
        clip: u64,
        from_start: bool,
        frames: i64,
    },
    Move {
        clip: u64,
        track: &'a str,
        at: f64,
    },
    Transition {
        clip: u64,
        frames: u32,
    },
    Speed {
        clip: u64,
        ratio: f64,
    },
    Seek(f64),
    Captions(&'a Path),
    CaptionTracks,
    CaptionStyle {
        font: &'a str,
        size: f64,
        color: &'a str,
        background: Option<&'a str>,
        center: bool,
        margin: f64,
    },
    BurnIn(bool),
    ExportCaptions(&'a Path),
    Gain {
        clip: u64,
        db: f64,
    },
    AudioRole {
        clip: u64,
        dialogue: bool,
    },
    DuckSettings {
        clip: u64,
        db: f64,
    },
    Duck(u64),
    InspectAudio(u64),
    Normalize {
        clip: u64,
        lufs: f64,
    },
    Lut {
        clip: u64,
        path: &'a Path,
    },
    Aspect {
        width: u32,
        height: u32,
    },
    TrackSubject(u64),
    Transform {
        clip: u64,
        value: Transform,
        at: Option<f64>,
    },
    Fit(u64),
    Frame {
        path: &'a Path,
        at: f64,
    },
    Export(Delivery<'a>),
    Comp {
        name: &'a str,
        width: u32,
        height: u32,
        fps: f64,
        duration: f64,
    },
    Title {
        text: &'a str,
        font: &'a str,
        x: f64,
        y: f64,
        size: f64,
        color: &'a str,
    },
    Background(&'a str),
    Rectangle {
        center: [f64; 2],
        size: [f64; 2],
        color: &'a str,
    },
    Keyframe {
        layer: u64,
        at: f64,
        value: Transform,
    },
    Enqueue {
        comp: &'a str,
        path: &'a Path,
        alpha: bool,
    },
    Render,
    Thumbnail(&'a Path),
    ResizePhoto {
        width: u32,
        height: u32,
    },
    Brand {
        text: &'a str,
        font: &'a str,
        x: f64,
        y: f64,
        size: f64,
        color: &'a str,
    },
    Logo(&'a Path),
    Png(&'a Path),
    Music(&'a Path),
    Sfx {
        path: &'a Path,
        at: f64,
    },
    TrackGain {
        track: u64,
        db: f64,
    },
    Bounce {
        path: &'a Path,
        duration: f64,
    },
    Autosave,
    UiInspect,
    /// The disposable desktop probe may accept Photo's software-only startup
    /// notice. No generic dialog confirmation is exposed to the shell.
    KeepSoftwareGraphics(&'a Value),
    Elements(&'a str),
    Click(&'a str),
    Key(&'a str),
    Resize {
        width: f32,
        height: f32,
    },
    Screenshot(&'a Path),
    Quit,
}
pub(crate) const VIDEO_TICKS_PER_SECOND: f64 = 254_016_000_000.;
fn ticks(seconds: f64) -> i64 {
    (seconds * VIDEO_TICKS_PER_SECOND).round() as i64
}
impl Transform {
    fn pair(self) -> (&'static str, Value) {
        match self {
            Self::Position(x, y) => ("position", json!([x, y])),
            Self::Scale(v) => ("scale", json!(v)),
        }
    }
}
impl Intent<'_> {
    pub(crate) fn encode(self, app: App) -> Result<(&'static str, Value)> {
        use Intent::*;
        let op = match self {
            Canvas { width, height } => (
                "project.new",
                if app == App::Animation {
                    json!({"width":width, "height":height, "fps":24})
                } else {
                    json!({"width":width, "height":height})
                },
            ),
            Shape {
                oval,
                bounds: [x, y, w, h],
                radius,
                fill,
            } => {
                ensure!(
                    [x, y, w, h, radius].iter().all(|v| v.is_finite())
                        && w > 0.
                        && h > 0.
                        && radius >= 0.,
                    "Choose valid artwork bounds."
                );
                let (name, mut shape) = if app == App::Animation {
                    (
                        if oval {
                            "artwork.ellipse"
                        } else {
                            "artwork.rectangle"
                        },
                        json!({"x":x,"y":y,"w":w,"h":h,"fill":fill,"stroke":null,"object":true}),
                    )
                } else {
                    (
                        "artwork.draw",
                        json!({"shape":if oval {"ellipse"} else {"rectangle"},
                        "x":x,"y":y,"width":w,"height":h,"fill":fill,"strokeWidth":0}),
                    )
                };
                if !oval {
                    shape["radius"] = json!(radius);
                }
                (name, shape)
            }
            Artwork(path) => ("artwork.export", json!({"path":path,"format":"svg"})),
            ArtworkPng(path) => ("artwork.export", json!({"path":path,"format":"png"})),
            AnimationKey(frame) => ("animation.key", json!({"frame":frame})),
            GoToFrame(frame) => ("animation.goto", json!({"frame":frame})),
            SelectAll => ("artwork.select_all", json!({})),
            Translate(x, y) => ("artwork.translate", json!({"dx":x,"dy":y})),
            Tween { smooth } => (
                "animation.tween",
                json!({"frame":0,"easing":if smooth {"QuadInOut"}else{"Linear"}}),
            ),
            DrawFrame { frame, path } => (
                "animation.frame",
                json!({"path":path,"frame":frame,"background":false}),
            ),
            DrawFrames(dir) => ("animation.frames", json!({"dir":dir,"background":true})),
            Commands => ("module.commands", json!({})),
            New(name) => (
                "project.new",
                match app {
                    App::Motion | App::Animation => json!({}),
                    App::Sound => json!({"name":name,"sample_rate":48000}),
                    _ => json!({"name":name}),
                },
            ),
            Open(path) => ("project.open", json!({"path":path})),
            Save(path) => ("project.save", json!({"path":path})),
            Inspect => ("project.inspect", json!({})),
            Import(path) => ("media.import", json!({"paths":[path]})),
            MediaStatus => ("media.status", json!({})),
            Sequence {
                name,
                width,
                height,
                fps,
            } => (
                "timeline.create",
                json!({"name":name,"width":width,"height":height,"fps":fps,"video":4,"audio":5}),
            ),
            ActivateSequence(id) => ("timeline.open", json!({"item":id})),
            Timeline => ("timeline.inspect", json!({})),
            Insert(p) => {
                ensure!(
                    p.duration.is_finite() && p.duration > 0. && p.at >= 0. && p.source_in >= 0.,
                    "Invalid clip interval"
                );
                let mut fields = json!({"item":p.item,"track":p.track,"seconds":p.at,"duration":{"seconds":p.duration},"sourceIn":{"seconds":p.source_in},"audio":p.audio});
                if p.audio && !p.track.starts_with('A') {
                    fields["audioTrack"] = json!(p.audio_track)
                }
                ("timeline.insert_clip", fields)
            }
            Trim {
                clip,
                from_start,
                frames,
            } => (
                "timeline.trim",
                json!({"clip":clip,"edge":if from_start {"in"}else{"out"},"mode":"regular","deltaFrames":frames}),
            ),
            Move { clip, track, at } => (
                "timeline.move",
                json!({"moves":[{"clip":clip,"track":track,"time":{"seconds":at}}]}),
            ),
            Transition { clip, frames } => (
                "timeline.add_transition",
                json!({"clip":clip,"edge":"in","effect":"cross_dissolve","frames":frames}),
            ),
            Speed { clip, ratio } => (
                "timeline.speed",
                json!({"clips":[clip],"speed":ratio*100.0,"maintainPitch":true,"ripple":false}),
            ),
            Seek(seconds) => ("timeline.seek", json!({"seconds":seconds})),
            Captions(path) => ("captions.import_srt", json!({"path":path})),
            CaptionTracks => ("captions.inspect", json!({})),
            CaptionStyle {
                font,
                size,
                color,
                background,
                center,
                margin,
            } => (
                "captions.style",
                json!({"track":"C1","font":font,"size":size,"color":color,"margin":margin,"anchor":if center{"middle"}else{"bottom"},"background":background.is_some(),"backgroundColor":background.unwrap_or("#00000000"),"outline":if background.is_some(){0}else{3},"outlineColor":"#000000"}),
            ),
            BurnIn(enabled) => ("captions.burn_in", json!({"burnCaptions":enabled})),
            ExportCaptions(path) => ("captions.export", json!({"path":path,"track":"C1"})),
            Gain { clip, db } => (
                "audio.set_gain",
                json!({"clips":[clip],"mode":"set","db":db}),
            ),
            AudioRole { clip, dialogue } => (
                "audio.role",
                json!({"clips":[clip],"type":if dialogue{"dialogue"}else{"music"}}),
            ),
            DuckSettings { clip, db } => (
                "audio.duck_settings",
                json!({"clips":[clip],"values":{"ducking.enabled":true,"ducking.against":["dialogue"],"ducking.reduceDb":-db.abs()}}),
            ),
            Duck(clip) => ("audio.duck_under_dialogue", json!({"clips":[clip]})),
            InspectAudio(clip) => ("audio.inspect", json!({"clips":[clip]})),
            Normalize { clip, lufs } => (
                "audio.normalize_loudness",
                json!({"clips":[clip],"target":lufs}),
            ),
            Lut { clip, path } => ("color.apply_lut", json!({"clip":clip,"path":path})),
            Aspect { width, height } => {
                ("reframe.set_aspect", json!({"width":width,"height":height}))
            }
            TrackSubject(clip) => (
                "reframe.track_subject",
                json!({"clips":[clip],"effect":"auto_reframe"}),
            ),
            Fit(clip) => ("reframe.fit", json!({"clips":[clip]})),
            Transform { clip, value, at } => {
                let (param, value) = value.pair();
                let mut args = json!({"clip":clip,"effect":"motion","param":param,"value":value});
                if let Some(t) = at {
                    args["time"] = json!(ticks(t));
                    args["keyframe"] = json!(true)
                }
                ("reframe.transform", args)
            }
            Frame { path, at } => (
                "render.frame_png",
                json!({"path":path,"format":"png","time":ticks(at)}),
            ),
            Export(d) => (
                "export.mp4",
                json!({"path":d.path,"format":"h264","audio":true,"audioCodec":"aac","burnCaptions":d.captions,"loudnessLufs":d.lufs,"width":d.width,"height":d.height,"hardwareEncoding":"auto","range":"entire","wait":true}),
            ),
            Comp {
                name,
                width,
                height,
                fps,
                duration,
            } => (
                "motion.comp_from_template",
                json!({"name":name,"width":width,"height":height,"frameRate":fps,"duration":duration}),
            ),
            Title {
                text,
                font,
                x,
                y,
                size,
                color,
            } => (
                "motion.title",
                json!({"text":text,"font":font,"size":size,"fill":color,"position":[x,y],"justify":"center"}),
            ),
            Rectangle {
                center,
                size,
                color,
            } => (
                "motion.rectangle",
                json!({"kind":"rect","name":"Panel","fill":color,"size":size,"position":center,"strokeWidth":0}),
            ),
            Background(color) => ("motion.background", json!({"color":color})),
            Keyframe { layer, at, value } => {
                let (param, v) = value.pair();
                let v = if param == "scale" { json!([v, v]) } else { v };
                (
                    "motion.keyframe",
                    json!({"layer":layer,"path":format!("transform/{param}"),"time":at,"value":v}),
                )
            }
            Enqueue { comp, path, alpha } => (
                "motion.enqueue",
                json!({"comp":comp,"format":"prores","proresProfile":if alpha{"4444"}else{"lt"},"channels":if alpha{"rgba"}else{"rgb"},"audio":"off","output":path}),
            ),
            Render => ("motion.render", json!({"wait":true})),
            Thumbnail(path) => ("photo.thumbnail_from_frame", json!({"path":path})),
            ResizePhoto { width, height } => {
                ("photo.resize", json!({"width":width,"height":height}))
            }
            Brand {
                text,
                font,
                x,
                y,
                size,
                color,
            } => (
                "photo.apply_brand",
                json!({"text":text,"font":font,"x":x,"y":y,"color":color,"size":size,"name":"Title"}),
            ),
            Logo(path) => ("photo.place", json!({"path":path})),
            Png(path) => ("photo.export_png", json!({"path":path,"format":"png"})),
            Music(path) => ("sound.music_bed", json!({"path":path,"at":0})),
            Sfx { path, at } => ("sound.sfx_at", json!({"path":path,"at":{"seconds":at}})),
            TrackGain { track, db } => ("sound.gain", json!({"tracks":[track],"db":db})),
            Bounce { path, duration } => (
                "sound.bounce",
                json!({"path":path,"format":"wav","start":0,"end":{"seconds":duration},"bit_depth":24}),
            ),
            Autosave => ("project.autosave", json!({})),
            UiInspect => ("ui.inspect", json!({})),
            KeepSoftwareGraphics(state) => {
                let dialog = &state["dialogs"][0];
                let id = dialog["id"].as_str().unwrap_or_default();
                ensure!(
                    app == App::Photo
                        && state["gpuFallbackNotice"]
                            == "No compatible hardware graphics adapter; using software graphics."
                        && state["perf"]["renderPath"]["current"]["kind"] == "softwareAdapter"
                        && state["dialog"].is_null()
                        && state["document"]["dirty"] != true
                        && id.bytes().all(|b| b.is_ascii_digit())
                        && id.parse::<u64>().is_ok()
                        && state["dialogs"]
                            == json!([{
                                "id": id, "key": null, "parent": null, "fields": {"choice":"proceed"}
                            }]),
                    "Photo needs your attention. Review the open dialog and retry."
                );
                ("ui.keep_software_graphics", json!({"dialog":id}))
            }
            Elements(prefix) => ("ui.elements", json!({"prefix":prefix})),
            Click(id) => ("ui.click", json!({"id":id})),
            Key(key) => ("ui.key", json!({"key":key})),
            Resize { width, height } => ("ui.resize", json!({"width":width,"height":height})),
            Screenshot(path) => ("ui.screenshot", json!({"path":path})),
            Quit => ("ui.quit", json!({})),
        };
        Ok(op)
    }
}
