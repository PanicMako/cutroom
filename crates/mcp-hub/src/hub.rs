use crate::{
    access::{Access, Purpose},
    author::{self, Checked, Drafts},
    capabilities,
    tools::app,
};
use acp_client::{read_message, write_message};
use anyhow::{Context, Result, bail, ensure};
use craft_adapter::{App, Endpoint, Intent, Session};
use media_brain::{Index, Library};
use planner::PlanIssue;
use planner::{Brief, EditPlan, agent, review};
use project::{Project, save_json};
use render_farm::{Output, Queue};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::{
    fs,
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

pub struct Hub {
    project: Project,
    server: String,
    editor: Option<Session>,
    document: Option<crate::editor::Document>,
    endpoint: Option<Endpoint>,
    queue: Queue,
    allowed: Vec<Value>,
    access: Access,
    drafts: Drafts,
    #[cfg(feature = "translations")]
    pub(crate) captions: Option<crate::captions::Draft>,
}
fn string<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    let text = args[key].as_str().context("Enter a value.")?;
    ensure!(
        !text.trim().is_empty() && text.chars().count() <= 2000,
        "Use a short, non-empty value."
    );
    Ok(text)
}
fn id(args: &Value) -> Result<&str> {
    let v = string(args, "id")?;
    ensure!(
        (1..=10).any(|n| v == format!("v{n}")),
        "Choose a version in this project."
    );
    Ok(v)
}
fn at(args: &Value) -> Result<f64> {
    args["at_s"]
        .as_f64()
        .filter(|&s| (0.0..=14400.).contains(&s))
        .context("Choose a time inside the edit.")
}
fn comment_id(args: &Value) -> Result<u64> {
    args["comment"]
        .as_u64()
        .filter(|&n| n > 0)
        .context("Choose a review comment.")
}
/// Describe actual validated values. The proposed rationale and comment summary
/// are agent-authored and must never stand in for the host's approval prompt.
fn approval_text(before: Option<&EditPlan>, after: &EditPlan, lib: &Library) -> String {
    let id = after.id.to_uppercase();
    let length = format!("{} scenes, {:.2} s", after.beats.len(), after.duration());
    let Some(before) = before else {
        return format!("Create {id} with {length}?");
    };
    // A title is usually the only change. Show the requested movie time,
    // not the beat-relative position stored inside the project file.
    for (i, (start, beat)) in after.timeline().enumerate() {
        if before.beats.get(i).is_some_and(|old| {
            beat.motion_graphics.len() == old.motion_graphics.len() + 1
                && beat.motion_graphics.starts_with(&old.motion_graphics)
        }) {
            let mut original = after.clone();
            let graphic = original.beats[i].motion_graphics.pop().unwrap();
            if &original == before {
                use planner::GraphicKind::*;
                let kind = match graphic.kind {
                    Title => "title",
                    LowerThird => "lower third",
                    Callout => "callout",
                    KineticText => "animated text",
                    LogoSting => "logo",
                    MissingShotCard => "missing shot card",
                };
                let at = start + graphic.at_s;
                let text = graphic
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                return format!(
                    "Update {id}? Add a {kind} at {at:.2}–{:.2} s.\n“{text}”",
                    at + graphic.duration_s
                );
            }
        }
    }
    let difference = review::diff(before, after, lib, "Edit");
    let mut prompt = format!("Update {id} ({length})?");
    for change in difference.changes.iter().take(6) {
        let value = if change.after.is_empty() {
            "Remove".to_string()
        } else {
            let mut text = change
                .after
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            text = text.replace("LowerThird ·", "Lower third ·");
            if text.chars().count() > 110 {
                text = text.chars().take(109).collect();
                text.push('…');
            }
            text
        };
        prompt.push_str(&format!("\n{} — {value}", change.field));
    }
    if difference.changes.len() > 6 {
        prompt.push_str(&format!(
            "\nAnd {} more changes.",
            difference.changes.len() - 6
        ));
    }
    prompt
}
fn digest(plan: &EditPlan) -> Value {
    json!({"id":plan.id,"strategy":plan.strategy,"duration_s":plan.duration(),"rationale":plan.rationale,
        "beats":plan.beats.iter().map(|b|json!([b.role,b.script_line])).collect::<Vec<_>>(),"flags":plan.flagged_lines})
}
fn safe_tree(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        ensure!(
            !ty.is_symlink(),
            "Relink the project files inside the project folder."
        );
        if ty.is_dir() {
            safe_tree(&entry.path())?;
        }
    }
    Ok(())
}
impl Hub {
    pub fn new(root: &Path, server: &str) -> Result<Self> {
        let allowed = capabilities(server);
        ensure!(
            !allowed.is_empty(),
            "Choose a project or editor tool server."
        );
        let project = Project::open(root)?;
        for child in [
            "index.sqlite",
            "project.toml",
            "media",
            "plans",
            "craft",
            "renders",
            "history.jsonl",
            "assets.json",
        ] {
            project.scoped(Path::new(child))?;
        }
        let progress = project.scoped(Path::new("renders/job.json"))?;
        let queue = Queue::new(move |e| {
            let _ = save_json(&progress, &e);
        });
        Ok(Self {
            project,
            server: server.into(),
            editor: None,
            document: None,
            endpoint: None,
            allowed,
            access: Access::default(),
            drafts: Drafts::default(),
            #[cfg(feature = "translations")]
            captions: None,
            queue,
        })
    }
    pub(crate) fn scope(&mut self, access: Access) {
        self.drafts.reads = access.reads.clone();
        self.drafts.compare = matches!(
            access.purpose,
            Purpose::Task(crate::Action::Storyboard | crate::Action::All)
        );
        self.access = access;
        let mut list = capabilities(&self.server);
        if self.access.purpose == Purpose::Chat {
            list.extend(crate::editor::operations(&self.server));
            if self.access.draft_brief.is_none()
                && let Some(tool) = list.iter_mut().find(|tool| tool["name"] == "validate_plan")
            {
                crate::revision::extend(tool);
            }
        }
        self.allowed = list
            .into_iter()
            .filter(|tool| self.access.permits(tool))
            .collect();
    }
    /// Keep bridge credentials with the desktop host. The remote agent sees
    /// the same project-scoped tool names as in a headless session.
    pub fn live(&mut self, endpoint: &Endpoint) -> Result<()> {
        ensure!(
            app(&self.server) == Some(endpoint.app),
            "Choose the matching editor."
        );
        // The bridge can never replace the document open in a workspace.
        self.allowed.retain(|tool| {
            !tool["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(".open"))
        });
        self.editor = None;
        if self.access.purpose == Purpose::Chat {
            let path = self
                .access
                .linked
                .get(&endpoint.app)
                .context("The editor does not have a linked project document.")?;
            self.document = Some(crate::editor::Document::bind(
                &self.project,
                endpoint.app,
                path.clone(),
                true,
            )?);
        }
        self.endpoint = Some(endpoint.clone());
        Ok(())
    }
    pub(crate) fn render_queue(&mut self, queue: Queue) {
        self.queue = queue;
    }
    #[cfg(feature = "translations")]
    pub(crate) fn captions_only(&mut self, draft: crate::captions::Draft) {
        if self.server == "cutroom-project" {
            self.allowed = crate::captions::tools();
            self.captions = Some(draft);
        } else {
            self.allowed
                .retain(|tool| tool["annotations"]["readOnlyHint"] == true);
        }
    }
    fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T> {
        Ok(serde_json::from_slice(&fs::read(
            self.project.scoped(Path::new(name))?,
        )?)?)
    }
    fn brief(&self) -> Result<Brief> {
        if let Some(draft) = &self.access.draft_brief {
            return Ok(draft.0.clone());
        }
        self.read("brief.json")
    }
    fn library(&self) -> Result<Library> {
        let lib = Index::open(&self.project.root)?.load()?;
        for m in &lib.media {
            ensure!(
                planner::editable(m)
                    && m.path
                        .canonicalize()?
                        .starts_with(self.project.root.join("media")),
                "Relink each source inside this project."
            );
            if let Some(proxy) = &m.proxy {
                ensure!(
                    proxy
                        .canonicalize()?
                        .starts_with(self.project.root.join("proxies")),
                    "Relink the proxy in this project."
                );
            }
        }
        Ok(lib)
    }
    fn plans(&self) -> Result<Vec<EditPlan>> {
        let n = self.brief()?.versions;
        ensure!((1..=10).contains(&n), "Choose one to ten versions.");
        (1..=n)
            .map(|i| self.read(&format!("plans/v{i}.json")))
            .collect()
    }
    fn base(&self, id: &str) -> Result<Option<EditPlan>> {
        let path = format!("plans/{id}.json");
        if self.project.scoped(Path::new(&path))?.is_file() {
            Ok(Some(self.read(&path)?))
        } else {
            Ok(None)
        }
    }
    fn plan_tool(&mut self, name: &str, args: &Value, brief: &Brief) -> Result<Value> {
        let lib = self.library()?;
        let submitted = if let Some(value) = args.get("revision") {
            if args.get("plan").is_some() {
                return Err(PlanIssue::new(
                    "revision",
                    "one_of",
                    "Send only revision or plan, never both.",
                )
                .into());
            }
            let revision: crate::revision::Revision = PlanIssue::decode(value)?;
            let base = self.drafts.viewed.get(&revision.id).ok_or_else(|| {
                PlanIssue::new(
                    "revision.id",
                    "read_first",
                    "Read this version with get_plan before changing it.",
                )
            })?;
            Some((revision.apply(base, &lib)?, "revision"))
        } else {
            args.get("plan")
                .map(|p| author::decode(p, brief, &lib))
                .transpose()?
        };
        if name == "validate_plan" {
            let (plan, notation) = submitted.ok_or_else(|| {
                PlanIssue::new("input", "required", "Supply an EditPlan to validate_plan.")
            })?;
            let id = plan.id.clone();
            let n = (1..=brief.versions)
                .position(|i| id == format!("v{i}"))
                .ok_or_else(|| {
                    PlanIssue::new(
                        "id",
                        "requested_version",
                        format!("Use v1 through v{} from the current brief.", brief.versions),
                    )
                })?;
            if self.drafts.compare {
                let expected = if n == 0 && brief.template.is_some() {
                    planner::Strategy::Custom
                } else {
                    planner::ALL[n % planner::ALL.len()]
                };
                if plan.strategy != expected {
                    return Err(PlanIssue::new(
                        "strategy",
                        "strategy_order",
                        format!("Use {} for {id}.", serde_json::to_string(&expected)?),
                    )
                    .into());
                }
                if plan.target.aspect != brief.aspect
                    || plan.target.loudness_lufs != brief.loudness_lufs
                    || brief
                        .duration_s
                        .is_some_and(|s| (s - plan.duration()).abs() > 0.5 / plan.target.fps)
                {
                    return Err(PlanIssue::new(
                        "target",
                        "brief",
                        "Use the duration, aspect and loudness requested by get_brief.",
                    )
                    .into());
                }
                if plan.strategy == planner::Strategy::StyleMatch
                    && brief.strength > 0.
                    && brief.series.is_none()
                {
                    let card = style_lib::starters();
                    let style = brief.style.as_ref().unwrap_or(&card[0]);
                    if plan.target.style_strength != brief.strength
                        || plan.target.median_shot_s != Some(style.pacing.median_shot_s)
                    {
                        return Err(PlanIssue::new("target.style_strength","style","Preserve the chosen style strength and median shot length from authoring_guide.").into());
                    }
                }
                self.drafts.distinct(&plan)?;
            }
            let before = self.base(&id)?;
            if self.access.purpose == Purpose::Chat
                && self.access.draft_brief.is_none()
                && before.as_ref() != self.drafts.viewed.get(&id)
            {
                return Err(PlanIssue::new(
                    "id",
                    "stale_base",
                    "Read the latest version with get_plan before validating the change.",
                )
                .into());
            }
            let reference = format!("{}-{}", id, uuid::Uuid::new_v4().simple());
            let answer = json!({"id":id,"valid":true,"validation_id":reference,"duration_s":plan.duration(),"saved":false,
                "shots":plan.beats.iter().flat_map(|b|&b.clips).filter(|c|c.picture()).count(),
                "captions":plan.cues().len(),"flags":plan.flagged_lines,"next":"Call write_plan with this validation_id to save exactly these decisions."});
            self.drafts.checked.insert(
                id,
                Checked {
                    after: plan,
                    before,
                    evidence: self.drafts.reads.evidence(notation),
                    reference,
                },
            );
            return Ok(answer);
        }
        let matching=self.drafts.checked.values().find(|draft|{
            match (&submitted,args.get("validation_id")) {
                (Some((after,_)),None)=>*after==draft.after,
                (None,Some(value))=>*value==draft.reference,
                _=>false
            }
        }).ok_or_else(|| PlanIssue::new("validation_id","validate_first","Call validate_plan on the new plan, then send only its validation_id to write_plan in this session."))?;
        if self.drafts.compare {
            if !matching.evidence.index_read || !matching.evidence.brief_read {
                return Err(PlanIssue::new("input","read_first","Call summary on cutroom-index and get_brief on cutroom-project, then validate again.").into());
            }
            self.drafts.distinct(&matching.after)?;
        }
        let id = matching.after.id.clone();
        if self.access.purpose == Purpose::Chat
            || matching
                .before
                .as_ref()
                .is_some_and(|v| v != &matching.after)
                && matches!(self.access.purpose, Purpose::Task(_))
        {
            let mut prompt = approval_text(matching.before.as_ref(), &matching.after, &lib);
            if self.access.draft_brief.is_some() {
                let next = self.drafts.saved.len() + 1;
                if id != format!("v{next}") {
                    return Err(PlanIssue::new(
                        "id",
                        "version_order",
                        format!(
                            "This is a new batch. Save v{next} next, without gaps or repeated IDs."
                        ),
                    )
                    .into());
                }
                prompt.push_str(&format!(
                    " Save the current brief with {next} approved cut{} so far ({} requested).",
                    if next == 1 { "" } else { "s" },
                    brief.versions
                ));
            }
            self.access.confirm(prompt)?;
        }
        self.access.wait()?;
        if self.access.draft_brief.is_some() && self.drafts.saved.is_empty() {
            // Leave partial batches unapproved even across an unexpected shutdown.
            planner::Inputs::invalidate(&self.project)?;
        }
        review::save_agent_plan(
            &self.project,
            &lib,
            &matching.after,
            matching.before.as_ref(),
            &matching.evidence,
        )?;
        let checked = self.drafts.checked.remove(&id).unwrap();
        self.drafts.saved.insert(id.clone(), checked.after);
        Ok(json!({"id":id,"saved":true}))
    }
    /// Build the approval from the same cuts the operation will use. Another
    /// window may save an edit while an approval is visible in this one.
    fn review_edit(
        &self,
        versions: &[&str],
        question: impl FnOnce(&[EditPlan]) -> Result<String>,
    ) -> Result<review::ReviewEdit<'_>> {
        if self.access.purpose != Purpose::Chat {
            return review::ReviewEdit::begin(&self.project);
        }
        let edit = review::ReviewEdit::confirmed(&self.project, versions, |plans| {
            self.access.confirm(question(plans)?)
        })?;
        if self.access.stop.cancelled() {
            return Err(
                crate::ToolIssue::new("action", "cancelled", "This request was stopped.").into(),
            );
        }
        Ok(edit)
    }

    fn project_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let brief = self.brief()?;
        if let Purpose::Task(crate::Action::Comment(wanted)) = self.access.purpose
            && name == "resolve_comment"
            && comment_id(args)? != wanted
        {
            return Err(crate::ToolIssue::new(
                "comment",
                "scope",
                "Apply the edit only to the requested comment.",
            )
            .into());
        }
        Ok(match name {
            "get_brief" => {
                self.drafts.reads.brief.store(true,Ordering::Release);
                let text = match &self.access.draft_brief {
                    Some(draft) => draft.1.clone(),
                    None => Project::open(&self.project.root)?.settings.brief,
                };
                json!({"brief":text,"options":brief})
            }
            "authoring_guide"=>author::guide(&brief,&self.library()?),
            "write_brief" => {
                let mut project = Project::open(&self.project.root)?;
                let prior = project.settings.brief.clone();
                project.settings.brief = string(args, "brief")?.to_owned();
                project.save()?;
                project.record("agent", name, json!({"before":prior,"after":project.settings.brief}))?;
                json!({"saved":true})
            }
            "get_brand_kit" => {
                if self.project.root.join("brand.json").is_file() {
                    self.read("brand.json")?
                } else {
                    json!({"kit":self.project.settings.brand_kit})
                }
            }
            "get_styles" => json!({"active":brief.style,"starters":style_lib::starters()}),
            "get_comments" => json!(review::comments(&self.project)?),
            "add_comment" => {
                let (version, time, note) = (id(args)?, at(args)?, string(args, "text")?);
                let edit = self.review_edit(&[version], |_| Ok(format!(
                    "Add a note to {version} at {time:.2} s? {note}"
                )))?;
                json!(edit.add_comment("agent", version, time, note)?)
            }
            "suggest_edit" => json!(review::propose(&self.project, &self.library()?, comment_id(args)?)?),
            "resolve_comment" => {
                let plan: EditPlan = PlanIssue::decode(&args["plan"])?;
                let lib = self.library()?;
                plan.validate(&lib)?;
                let note = comment_id(args)?;
                let summary = string(args, "summary")?;
                let edit = self.review_edit(&[&plan.id], |plans| Ok(format!(
                    "Resolve note {note} and apply this edit? {}",
                    approval_text(Some(&plans[0]), &plan, &lib)
                )))?;
                json!(edit.resolve(&lib, note, &plan, summary, "agent")?)
            }
            "mix_versions" => {
                let lib = self.library()?;
                let version = id(args)?;
                let sources = [string(args, "hook")?, string(args, "middle")?, string(args, "ending")?];
                let [hook, middle, ending] = sources;
                let edit = self.review_edit(&[version, hook, middle, ending], |plans| {
                    let mixed = review::mix(&lib, version, &plans[1], &plans[2], &plans[3])?;
                    Ok(format!("Replace {version} with the opening from {hook}, middle from {middle} and ending from {ending}? The new cut is {:.2} s.", mixed.duration()))
                })?;
                json!(edit.mix_versions(&lib, version, sources, "agent")?)
            }
            "undo" | "redo" => {
                let direction = if name == "undo" { review::Direction::Undo } else { review::Direction::Redo };
                let lib = self.library()?;
                let version = id(args)?;
                let edit = self.review_edit(&[version], |plans| {
                    let history = review::history(&self.project, version)?;
                    let target = match direction {
                        review::Direction::Undo => history.undo.last().map(|revision| &revision.before),
                        review::Direction::Redo => history.redo.last().map(|revision| &revision.after),
                    }.ok_or_else(|| crate::ToolIssue::new("id", "history_empty", "There are no more edits in this direction. Read the project history."))?;
                    Ok(format!("{direction:?} the edit in {}?\n{}", version.to_uppercase(), approval_text(Some(&plans[0]), target, &lib)))
                })?;
                digest(&edit.restore(&lib, version, direction, "agent")?)
            }
            "get_history" => json!(
                self.project
                    .history()?
                    .into_iter()
                    .rev()
                    .take(30)
                    .map(|e| json!({"time_ms":e["time_ms"],"actor":e["actor"],"action":e["action"],"id":e["detail"]["id"]}))
                    .collect::<Vec<_>>()
            ),
            "get_plan" if self.access.draft_brief.is_some() => {
                let saved = self.drafts.saved.get(id(args)?).ok_or_else(||
                    crate::ToolIssue::new("id","new_batch","There is no saved cut with that ID in this batch. Use authoring_guide to plan from the footage."))?;
                json!(saved)
            }
            "get_plan" => {
                let version = id(args)?;
                let plan: EditPlan = self.read(&format!("plans/{version}.json"))?;
                ensure!(plan.id == version,"This storyboard was renamed.");
                if self.access.purpose == Purpose::Chat {
                    self.drafts.viewed.insert(version.to_string(),plan.clone());
                }
                json!(plan)
            },
            "prepare_versions" => {
                let lib = self.library()?;
                self.drafts.reads.candidates.store(true,Ordering::Release);
                let mut plans = planner::plan_versions(&lib, &brief)?;
                if let Some(r) = args.get("rationales") {
                    let reasons: Vec<String> = serde_json::from_value(r.clone())?;
                    ensure!(reasons.len() == plans.len(), "Write one rationale per version.");
                    for (p, reason) in plans.iter_mut().zip(reasons) {
                        p.rationale = reason;
                        p.validate(&lib)?;
                    }
                }
                for plan in &plans {
                    let base=self.base(&plan.id)?;
                    if base.as_ref().is_some_and(|v| v!=plan) && self.access.purpose!=Purpose::Standalone{
                        self.access.confirm(format!("Replace {} with the offline planner’s storyboard?",plan.id))?;
                    }
                    review::save_agent_plan(&self.project,&lib,plan,base.as_ref(),&self.drafts.reads.evidence("prepared"))?;
                }
                json!(plans.iter().map(digest).collect::<Vec<_>>())
            }
            "list_plans" if self.access.draft_brief.is_some() => json!((1..=self.drafts.saved.len())
                .filter_map(|i|self.drafts.saved.get(&format!("v{i}"))).map(digest).collect::<Vec<_>>()),
            "list_plans" => json!(self.plans()?.iter().map(digest).collect::<Vec<_>>()),
            "script_from_footage" => json!(planner::script_from_footage(&self.library()?)),
            "hooks" => json!(planner::hooks(&self.library()?)),
            "missing_shot_graphic" => {
                let line = args["line"].as_u64().context("Choose a missing line.")?;
                let lib = self.library()?;
                let missing = lib.missing().find(|l| l.number == line as usize).context("This line is already covered.")?;
                json!({"kind":"missing_shot_card","text":missing.text,"at_s":0.0,"duration_s":2.0})
            }
            "write_plan" | "validate_plan" => self.plan_tool(name,args,&brief)?,
            "plan_versions" => {
                self.drafts.reads.candidates.store(true,Ordering::Release);
                agent::call(&self.project, &self.library()?, &brief, name, args)?
            }
            _ => bail!("Choose a project tool."),
        })
    }
    fn render_call(&self, name: &str, args: &Value) -> Result<Value> {
        if name == "job_status" {
            return Ok(self
                .read("renders/job.json")
                .unwrap_or(json!({"stage":"Ready"})));
        }
        let p = &self.project;
        let library = self.library()?;
        let plans = self.plans()?;
        for (i, plan) in plans.iter().enumerate() {
            ensure!(
                plan.id == format!("v{}", i + 1),
                "Restore the storyboard version order."
            );
            plan.validate(&library)?;
        }
        for folder in ["craft", "renders", "plans"] {
            safe_tree(&p.root.join(folder))?;
        }
        let result = match name {
            "preview" => {
                let outputs = render_farm::previews(p, &library, &plans, &self.queue)?;
                json!({"ready":outputs.len(),"files":outputs.iter().map(|o|&o.movie).collect::<Vec<_>>()})
            }
            "export" => {
                let previews: Vec<Output> = self.read("renders/previews/index.json")?;
                for o in &previews {
                    p.scoped(&o.movie)?;
                }
                let report = render_farm::export(p, &library, &plans, previews, &self.queue)?;
                json!({"movies":report.versions,"thumbnails":report.pack.thumbnails.len(),"report":"report.json"})
            }
            "frame" => {
                let version = id(args)?;
                let at = at(args)?;
                ensure!(
                    plans.iter().any(|p| p.id == version && at < p.duration()),
                    "Choose a frame inside the edit."
                );
                let path = PathBuf::from(format!("renders/previews/{version}-{at:.3}.png"));
                render_farm::frame(
                    p,
                    &PathBuf::from(format!("craft/film/{version}-preview.fcproj")),
                    at,
                    &p.root.join(&path),
                    &self.queue,
                )?;
                json!({"frame":path})
            }
            _ => bail!("Choose a render tool."),
        };
        p.record("agent", name, result.clone())?;
        Ok(result)
    }
    fn editor_document(&self, app: App, args: &Value) -> Result<PathBuf> {
        let index = args
            .get("index")
            .map_or(Some(1), Value::as_u64)
            .filter(|i| (1..=100).contains(i))
            .context("Choose a project asset.")?;
        let relative = match app {
            App::Video => {
                let version = id(args)?;
                let master = format!("craft/film/{version}.fcproj");
                if self.project.root.join(&master).is_file() {
                    master
                } else {
                    format!("craft/film/{version}-preview.fcproj")
                }
            }
            App::Sound => format!("craft/sound/{}/mix.scraft", id(args)?),
            App::Photo => {
                id(args)?;
                format!("craft/photo/cover-{index}.psd")
            }
            App::Motion => {
                let version = id(args)?;
                let plan: EditPlan = self.read(&format!("plans/{version}.json"))?;
                ensure!(plan.id == version, "This storyboard was renamed.");
                for preview in [false, true] {
                    let path = render_farm::publish::Selection::Graphic(index as usize - 1)
                        .document(&plan, preview)
                        .context("Choose a graphic in this version.")?;
                    let file = self.project.scoped(&path)?;
                    if file.is_file() {
                        return Ok(file);
                    }
                }
                bail!("Render the graphic first.")
            }
            App::Vector | App::Animation => {
                return render_farm::artwork::Design::latest(&self.project, app)
                    .map(|(_, document)| document)
                    .context("Save artwork or a scene in this project first.");
            }
        };
        self.project.scoped(Path::new(&relative))
    }
    fn editor_call(&mut self, app: App, name: &str, args: &Value) -> Result<Value> {
        let verb = name
            .split_once('.')
            .context("Use a qualified editor tool.")?
            .1;
        let chat = self.access.purpose == Purpose::Chat;
        let writable = chat && matches!(app, App::Video | App::Motion | App::Photo | App::Sound);
        if verb == "open" {
            ensure!(
                self.endpoint.is_none(),
                "An open editor cannot be replaced."
            );
            let path = self.editor_document(app, args)?;
            let binding = writable
                .then(|| crate::editor::Document::bind(&self.project, app, path.clone(), false))
                .transpose()?;
            let mut session = Session::headless(app, &self.project.root)?;
            let mut result = session.execute(Intent::Open(&path))?;
            if let Some(doc) = &binding {
                doc.inspect(&self.project, &mut session)?;
            }
            self.editor = Some(session);
            self.document = binding;
            crate::editor::scrub(&mut result);
            return Ok(result);
        }
        if writable && self.document.is_none() {
            return Err(crate::ToolIssue::new(
                "id",
                "open_first",
                "Call this editor's open tool with a version ID, then inspect the document.",
            )
            .into());
        }
        if self.editor.is_none() {
            self.editor = Some(match &self.endpoint {
                Some(ep) => Session::bridge(ep, &self.project.root)?,
                None => Session::headless(app, &self.project.root)?,
            });
        }
        let session = self.editor.as_mut().unwrap();
        if !matches!(verb, "timeline" | "inspect" | "seek") {
            ensure!(writable, "This session is read only.");
            let doc = self.document.as_ref().context("Choose a document first.")?;
            let result = doc.edit(&self.project, session, &self.access, name, args);
            if self.endpoint.is_none() {
                self.editor = None;
                self.document = None;
            }
            return result;
        }
        let current = self
            .document
            .as_ref()
            .map(|d| d.inspect(&self.project, session))
            .transpose()?;
        let mut result = match verb {
            "timeline" => session.execute(Intent::Timeline)?,
            "inspect" => match current {
                Some(state) => state,
                None => session.execute(Intent::Inspect)?,
            },
            "seek" => session.execute(Intent::Seek(at(args)?))?,
            _ => unreachable!(),
        };
        crate::editor::scrub(&mut result);
        if verb == "seek" {
            self.project
                .record("agent", name, json!({"at_s":at(args)?}))?;
        }
        Ok(result)
    }
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let tool = self
            .allowed
            .iter()
            .find(|t| t["name"] == name)
            .context("Tool unavailable for this project.")?;
        self.access.wait()?;
        let write_guard = self.access.write.clone();
        let _lock = if tool["annotations"]["readOnlyHint"] == true {
            None
        } else {
            Some(
                write_guard
                    .lock()
                    .map_err(|_| anyhow::anyhow!("The edit was interrupted. Try again."))?,
            )
        };
        self.access.wait()?;
        let schema = &tool["inputSchema"];
        let fields = args
            .as_object()
            .context("Supply the tool's input fields.")?;
        ensure!(
            fields.keys().all(|k| schema["properties"].get(k).is_some()),
            "Only documented project fields are accepted."
        );
        if let Some(required) = schema["required"].as_array() {
            ensure!(
                required
                    .iter()
                    .all(|k| k.as_str().is_some_and(|s| fields.contains_key(s))),
                "Check required tool fields."
            );
        }
        #[cfg(feature = "translations")]
        if let Some(draft) = self.captions.as_mut() {
            return draft.call(name, args);
        }
        match self.server.as_str() {
            "cutroom-index" => {
                let value =
                    media_brain::service::query(&Index::open(&self.project.root)?, name, args)?;
                if name == "summary" {
                    self.drafts.reads.index.store(true, Ordering::Release);
                }
                Ok(value)
            }
            "cutroom-project" => self.project_call(name, args),
            "cutroom-render" => self.render_call(name, args),
            s => self.editor_call(app(s).unwrap(), name, args),
        }
    }
    fn explain(&self, name: &str, args: &Value) -> Value {
        let Some(tool) = self.allowed.iter().find(|t| t["name"] == name) else {
            return json!({"rule":"scope","correction":"Use tools/list. This operation is unavailable in the current task or editor."});
        };
        let schema = &tool["inputSchema"];
        if let Some(missing) = schema["required"].as_array().and_then(|a| {
            a.iter()
                .find_map(|k| k.as_str().filter(|k| args.get(k).is_none()))
        }) {
            return json!({"field":missing,"rule":"required","correction":"Provide this field using the type in tools/list."});
        }
        if args
            .as_object()
            .is_none_or(|a| a.keys().any(|k| schema["properties"].get(k).is_none()))
        {
            return json!({"rule":"properties","allowed":schema["properties"].as_object().map(|m|m.keys().collect::<Vec<_>>()),"correction":"Remove unknown fields and do not supply paths."});
        }
        let (field, rule, correction) = match name {
            "get_plan" | "list_plans" => (
                "id",
                "plan_missing",
                "Choose a saved version (v1 to v10). Validate and write all requested plans before listing.",
            ),
            "prepare_versions" | "plan_versions" => (
                "rationales",
                "candidates",
                "Check the brief and picture sources. If supplying rationales, use one short line per version.",
            ),
            "preview" | "export" => (
                "id",
                "render",
                "Confirm all requested plans have been saved, sources are online and editors are installed. Export requires current previews.",
            ),
            "resolve_comment" | "suggest_edit" => (
                "comment",
                "review",
                "Read get_comments and get_plan. Change only the beat at the open note or its mix and keep the same target.",
            ),
            "get_transcript" | "get_beats" | "list_shots" | "get_flags" | "get_keyframes" => (
                "media_id",
                "index",
                "Use a full indexed media ID from summary. Keep range start before end.",
            ),
            "write_plan" | "validate_plan" => (
                "plan",
                "stale_or_unavailable",
                "Read the current plan, brief and index. Validate your revised plan again before saving.",
            ),
            "add_comment" | "frame" => (
                "at_s",
                "time",
                "Choose a saved version and a time from zero up to its duration.",
            ),
            _ if app(&self.server).is_some() => (
                "id",
                "document",
                "Select an existing version and document. Check the editor is enabled and use IDs returned by inspect or timeline.",
            ),
            _ => (
                "input",
                "project",
                "Check the advertised tool fields and confirm that the project and its media are available.",
            ),
        };
        json!({"tool":name,"field":field,"rule":rule,"correction":correction})
    }
    pub fn handle(&mut self, request: &Value) -> Option<Value> {
        let id = request.get("id")?;
        let p = &request["params"];
        let result = match request["method"].as_str()? {
            "initialize" => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":self.server,"version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => {
                if let Some(tx) = &self.access.listing {
                    let names = self
                        .allowed
                        .iter()
                        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
                        .collect();
                    let _ = tx.send((self.server.clone(), names));
                }
                json!({"tools":self.allowed})
            }
            "tools/call" if self.access.listing.is_some() => {
                json!({"isError":true,"content":[{"type":"text","text":"Connection checks can only list tools."}]})
            }
            "tools/call" => {
                let name = p["name"].as_str().unwrap_or_default();
                let args = p.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let activity = self
                    .access
                    .activity
                    .clone()
                    .filter(|_| self.allowed.iter().any(|t| t["name"] == name));
                if let Some(notify) = &activity {
                    notify(name.into(), None);
                }
                let response = self.call(name, &args);
                if let Some(notify) = activity {
                    notify(name.into(), Some(response.is_ok()));
                }
                match response {
                    Ok(result) => {
                        json!({"content":[{"type":"text","text":result.to_string()}],"isError":false})
                    }
                    Err(error) => {
                        let issue = if let Some(issue) = error.downcast_ref::<PlanIssue>() {
                            json!(issue)
                        } else if let Some(issue) = error.downcast_ref::<crate::ToolIssue>() {
                            json!(issue)
                        } else {
                            self.explain(name, &args)
                        };
                        json!({"content":[{"type":"text","text":issue.to_string()}],"isError":true})
                    }
                }
            }
            _ => {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Choose a listed project tool."}}),
                );
            }
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    pub fn serve(&mut self, mut reader: impl BufRead, mut writer: impl Write) -> Result<()> {
        while !reader.fill_buf()?.is_empty() {
            let request = read_message(&mut reader)?;
            if let Some(reply) = self.handle(&request) {
                write_message(&mut writer, &reply)?;
            }
        }
        Ok(())
    }
}
