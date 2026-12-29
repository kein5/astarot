//! Command-line workflow editor and live controller for ASTAROT (`astarot-cli-2`).
mod mcp;
mod scaffold;

use astarot_core::controller::live::{
    CliErrorDetails, CliErrorEnvelope, CliSuccessEnvelope, CliWarning, LiveFeature, LiveRequest,
    LiveResponse, PluginPackResponse, PluginValidateActionDto, PluginValidateFileDto,
    PluginValidateNodeDto, PluginValidateResponse, transport::LiveClient,
};
use astarot_core::controller::messages::plan::graph::{
    self, GraphOp, Library, PlanError, Request, Response, Summary,
};
use astarot_i18n::keys::cli as cli_text;
use serde_json::Value;
use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

fn parse_explicit_lang(raw: &str) -> Result<&'static str> {
    match raw {
        "en" => Ok("en"),
        "ja" => Ok("ja"),
        _ => Err(Usage),
    }
}

fn detect_system_language() -> &'static str {
    let lc_all = env::var("LC_ALL").ok().filter(|v| !v.trim().is_empty());
    let lc_messages = env::var("LC_MESSAGES").ok().filter(|v| !v.trim().is_empty());
    let lang = env::var("LANG").ok().filter(|v| !v.trim().is_empty());
    if lc_all.is_some() || lc_messages.is_some() || lang.is_some() {
        return astarot_core::config::infer_linux_ui_language(
            lc_all.as_deref().or(lc_messages.as_deref()),
            lang.as_deref(),
        );
    }
    #[cfg(windows)]
    {
        // Primary language ID 0x11 is LANG_JAPANESE.
        let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        if (lang_id & 0x03ff) == 0x11 {
            return "ja";
        }
    }
    "en"
}

/// Extracts `--lang en|ja` before full parsing so Usage errors localize in the requested language.
fn preselect_language(args: &[String]) -> &'static str {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--lang"
            && let Some(next) = args.get(i + 1)
            && let Ok(lang) = parse_explicit_lang(next)
        {
            return lang;
        }
        i += 1;
    }
    detect_system_language()
}

#[derive(Debug)]
enum Error {
    Usage,
    Plan(PlanError),
}
use Error::Usage;
type Result<T> = std::result::Result<T, Error>;
impl From<PlanError> for Error {
    fn from(e: PlanError) -> Self {
        Self::Plan(e)
    }
}

impl Error {
    fn report(self, json_mode: bool, lang: &str) -> ExitCode {
        use PlanError::*;
        let (status, code, message, details): (u8, &str, String, Option<CliErrorDetails>) = match self {
            Usage => (
                2,
                "Usage",
                cli_text::errors::USAGE.text_for(lang).to_owned(),
                None,
            ),
            Error::Plan(e) => match e {
                NotFound => (
                    3,
                    "NotFound",
                    cli_text::errors::NOT_FOUND.text_for(lang).to_owned(),
                    None,
                ),
                RevisionConflict => (
                    4,
                    "RevisionConflict",
                    cli_text::errors::REVISION_CONFLICT.text_for(lang).to_owned(),
                    None,
                ),
                EditorDirty => (
                    4,
                    "EditorDirty",
                    cli_text::errors::EDITOR_DIRTY.text_for(lang).to_owned(),
                    None,
                ),
                OutputExists => (
                    4,
                    "OutputExists",
                    cli_text::errors::OUTPUT_EXISTS.text_for(lang).to_owned(),
                    None,
                ),
                UnresolvedNodes => (
                    3,
                    "UnresolvedNodes",
                    cli_text::errors::UNRESOLVED_NODES.text_for(lang).to_owned(),
                    None,
                ),
                ValidationFailed(issues) => (
                    3,
                    "ValidationFailed",
                    cli_text::errors::VALIDATION_FAILED.text_for(lang).to_owned(),
                    Some(CliErrorDetails::ValidationIssues { issues }),
                ),
                GraphEditError(reason) => (
                    3,
                    "GraphEditError",
                    reason.clone(),
                    Some(CliErrorDetails::Reason { reason }),
                ),
                ConsentRequired(reason) => (
                    3,
                    "ConsentRequired",
                    cli_text::errors::CONSENT_REQUIRED.text_for(lang).to_owned(),
                    Some(CliErrorDetails::Reason { reason }),
                ),
                SizeLimitExceeded => (
                    3,
                    "SizeLimitExceeded",
                    cli_text::errors::SIZE_LIMIT_EXCEEDED.text_for(lang).to_owned(),
                    None,
                ),
                PolicyDenied => (
                    3,
                    "PolicyDenied",
                    cli_text::errors::POLICY_DENIED.text_for(lang).to_owned(),
                    None,
                ),
                LiveUnavailable => (
                    5,
                    "LiveUnavailable",
                    cli_text::errors::LIVE_UNAVAILABLE.text_for(lang).to_owned(),
                    None,
                ),
                LiveDisabled => (
                    5,
                    "LiveDisabled",
                    cli_text::errors::LIVE_DISABLED.text_for(lang).to_owned(),
                    None,
                ),
                CapabilityDenied(capability) => (
                    5,
                    "CapabilityDenied",
                    cli_text::errors::CAPABILITY_DENIED.text_for(lang).to_owned(),
                    Some(CliErrorDetails::Capability { capability }),
                ),
                ProtocolMismatch => (
                    5,
                    "ProtocolMismatch",
                    cli_text::errors::PROTOCOL_MISMATCH.text_for(lang).to_owned(),
                    None,
                ),
                WorkflowBusy(reasons) => (
                    5,
                    "WorkflowBusy",
                    cli_text::errors::WORKFLOW_BUSY.text_for(lang).to_owned(),
                    Some(CliErrorDetails::Reasons { reasons }),
                ),
                LockTimeout => (
                    6,
                    "LockTimeout",
                    cli_text::errors::LOCK_TIMEOUT.text_for(lang).to_owned(),
                    None,
                ),
                Timeout => (
                    6,
                    "Timeout",
                    cli_text::errors::TIMEOUT.text_for(lang).to_owned(),
                    None,
                ),
                Io => (
                    6,
                    "Io",
                    cli_text::errors::IO.text_for(lang).to_owned(),
                    None,
                ),
            },
        };
        if json_mode {
            let envelope = CliErrorEnvelope::v2(code, message, details);
            let _ = writeln!(
                io::stdout(),
                "{}",
                serde_json::to_string(&envelope).expect("CliErrorEnvelope serializes")
            );
        } else {
            eprintln!("{code}: {message}");
            if let Some(CliErrorDetails::ValidationIssues { issues }) = details {
                for issue in issues {
                    eprintln!("{}", Value::String(issue));
                }
            }
        }
        ExitCode::from(status)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    File,
    Live,
}

#[derive(Default)]
struct Args {
    mode: Mode,
    lang: Option<&'static str>,
    words: Vec<String>,
    dir: Option<PathBuf>,
    rev: Option<u64>,
    help: bool,
    dry: bool,
    with_ports: bool,
    splice: bool,
    name: Option<String>,
    preset: Option<PathBuf>,
    xy: Option<[i32; 2]>,
    offset: Option<[i32; 2]>,
    confirm_name: Option<String>,
    token: Option<String>,
    expected_order: Option<Vec<u64>>,
    expected_observation: Option<String>,
}

fn once<T>(slot: &mut Option<T>, v: T) -> Result<()> {
    if slot.replace(v).is_some() { Err(Usage) } else { Ok(()) }
}

fn parse_pair(raw: &str) -> Result<[i32; 2]> {
    let (x, y) = raw.split_once(',').ok_or(Usage)?;
    Ok([x.parse().map_err(|_| Usage)?, y.parse().map_err(|_| Usage)?])
}

fn parse_i32_token(raw: &str) -> Result<i32> {
    raw.parse::<i32>().map_err(|_| Usage)
}

fn parse_order_list(raw: &str) -> Result<Vec<u64>> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    raw.split(',')
        .map(|part| part.parse::<u64>().map_err(|_| Usage))
        .collect()
}

impl Args {
    fn parse(args: Vec<String>) -> Result<Self> {
        let mut a = Self::default();
        let mut iter = args.into_iter().peekable();
        let mut mode = None;
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--config-dir" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.dir, v.into())?;
                }
                "--expected-rev" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.rev, v.parse().map_err(|_| Usage)?)?;
                }
                "--name" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.name, v)?;
                }
                "--preset" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.preset, v.into())?;
                }
                "--xy" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.xy, parse_pair(&v)?)?;
                }
                "--offset" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.offset, parse_pair(&v)?)?;
                }
                // Preserve exact bytes (including spaces or leading dashes) for 3-field delete confirmation.
                "--confirm-name" => {
                    let v = iter.next().ok_or(Usage)?;
                    once(&mut a.confirm_name, v)?;
                }
                "--token" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.token, v)?;
                }
                "--expected-order" => {
                    let v = iter.next().ok_or(Usage)?;
                    once(&mut a.expected_order, parse_order_list(&v)?)?;
                }
                "--expected-observation" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.expected_observation, v)?;
                }
                "--help" | "-h" => a.help = true,
                "--with-ports" => a.with_ports = true,
                "--splice" => a.splice = true,
                "--dry-run" => a.dry = true,
                "--json" => (),
                "--mode" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut mode, v)?;
                }
                "--lang" => {
                    let v = iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage)?;
                    once(&mut a.lang, parse_explicit_lang(&v)?)?;
                }
                "-" => a.words.push(arg),
                // Allow negative coordinates for `graph node mv PLAN NODE X Y`.
                s if s.starts_with('-')
                    && s.len() > 1
                    && s[1..].chars().all(|c| c.is_ascii_digit())
                    && a.words.first().map(String::as_str) == Some("graph")
                    && a.words.get(1).map(String::as_str) == Some("node")
                    && a.words.get(2).map(String::as_str) == Some("mv") =>
                {
                    a.words.push(arg);
                }
                s if s.starts_with('-') => return Err(Usage),
                _ => a.words.push(arg),
            }
        }
        a.mode = match mode.as_deref() {
            None | Some("file") => Mode::File,
            Some("live") => Mode::Live,
            _ => return Err(Usage),
        };
        Ok(a)
    }

    fn request(&self, library: &Library, observed: &mut Option<u64>) -> Result<Request> {
        use Request::*;
        let args: Vec<_> = self.words.iter().map(String::as_str).collect();
        let [axis, action, rest @ ..] = args.as_slice() else {
            return Err(Usage);
        };
        let operation = (*axis, *action);
        if (self.with_ports && operation != ("graph", "json"))
            || (self.splice && operation != ("graph", "rm"))
            || (self.xy.is_some() && operation != ("graph", "add"))
            || (self.offset.is_some() && operation != ("graph", "dup"))
            || (self.preset.is_some() && !matches!(operation, ("plan", "save" | "apply")))
            || (self.name.is_some() && !matches!(operation, ("plan", "save" | "apply") | ("graph", "add")))
            || (self.rev.is_some() && operation == ("plan", "apply"))
        {
            return Err(Usage);
        }
        let mut resolve = |s: &str| resolve(library, s, observed);
        Ok(match (operation, rest) {
            (("plan", "list"), []) => ListPlans,
            (("plan", "show"), [s]) => GetPlan(resolve(s)?),
            (("plan", "validate"), [s]) => {
                let file = |path: &str| -> Result<Request> {
                    Ok(ValidateDocument {
                        bytes: graph::read_document(Path::new(path))?,
                        graph: false,
                    })
                };
                if let Some(path) = s.strip_prefix("file:") {
                    file(path)?
                } else {
                    match resolve(s) {
                        Ok(id) => ValidatePlan(id),
                        Err(Error::Plan(PlanError::NotFound))
                            if !s.starts_with("name:")
                                && (Path::new(s).is_file()
                                    || s.ends_with(".json")
                                    || s.contains(std::path::is_separator)) =>
                        {
                            file(s)?
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            (("graph", "validate"), ["-"]) => {
                let mut bytes = Vec::new();
                io::stdin()
                    .take(65537)
                    .read_to_end(&mut bytes)
                    .map_err(|_| PlanError::Io)?;
                ValidateDocument { bytes, graph: true }
            }
            (("graph", "validate"), [s]) => ValidatePlan(resolve(s)?),
            (("plan", "save"), [s]) => match (&self.name, &self.preset) {
                (Some(name), None) => SavePlan {
                    id: resolve(s)?,
                    name: name.clone(),
                },
                (None, Some(_)) => ExportPreset(resolve(s)?),
                _ => return Err(Usage),
            },
            (("plan", "apply"), []) => ImportPreset {
                bytes: graph::read_document(self.preset.as_deref().ok_or(Usage)?)?,
                name: self.name.clone().unwrap_or_else(|| "Imported".into()),
            },
            (("plan", "apply"), [_]) if self.preset.is_none() && self.name.is_none() => {
                return Err(PlanError::LiveUnavailable.into());
            }
            (("plan", "rm" | "undo-delete" | "reorder"), _) | (("live", _), _) => {
                return Err(PlanError::LiveUnavailable.into());
            }
            (("graph", "json"), [s]) => GetGraph {
                id: resolve(s)?,
                with_ports: self.with_ports,
            },
            (("graph", "node"), [sub, plan, params @ ..]) => {
                let id = resolve(plan)?;
                let ops = match (*sub, params) {
                    ("enable", [node_id]) => vec![GraphOp::SetNodeEnabled {
                        id: (*node_id).into(),
                        enabled: true,
                    }],
                    ("disable", [node_id]) => vec![GraphOp::SetNodeEnabled {
                        id: (*node_id).into(),
                        enabled: false,
                    }],
                    ("set", [node_id, pairs @ ..]) if !pairs.is_empty() => pairs
                        .iter()
                        .map(|pair| {
                            let (key, value) = pair.split_once('=').ok_or(Usage)?;
                            Ok(GraphOp::SetNodeSetting {
                                id: (*node_id).into(),
                                key: key.into(),
                                value: value.into(),
                            })
                        })
                        .collect::<Result<_>>()?,
                    ("clear", [node_id]) => vec![GraphOp::ClearNodeSettings {
                        id: (*node_id).into(),
                    }],
                    ("rename", [node_id, new_name]) => vec![GraphOp::RenameNode {
                        id: (*node_id).into(),
                        name: (*new_name).into(),
                    }],
                    ("mv", [node_id, x, y]) => vec![GraphOp::MoveNode {
                        id: (*node_id).into(),
                        xy: [parse_i32_token(x)?, parse_i32_token(y)?],
                    }],
                    _ => return Err(Usage),
                };
                MutateGraph { id, ops }
            }
            (("graph", "batch"), [plan, "-"]) => {
                let id = resolve(plan)?;
                let mut bytes = Vec::new();
                io::stdin()
                    .take(262_145)
                    .read_to_end(&mut bytes)
                    .map_err(|_| PlanError::Io)?;
                if bytes.len() > 262_144 {
                    return Err(PlanError::SizeLimitExceeded.into());
                }
                let ops: Vec<GraphOp> = serde_json::from_slice(&bytes)
                    .map_err(|e| PlanError::ValidationFailed(vec![format!("invalid batch JSON: {e}")]))?;
                MutateGraph { id, ops }
            }
            (("graph", action), [s, params @ ..]) => {
                let ops = match (action, params) {
                    ("set", [_, ..]) => params
                        .iter()
                        .map(|pair| {
                            let (key, value) = pair.split_once('=').ok_or(Usage)?;
                            Ok(GraphOp::SetPlanField {
                                key: key.into(),
                                value: value.into(),
                            })
                        })
                        .collect::<Result<_>>()?,
                    ("add", [kind]) => vec![GraphOp::AddNode {
                        kind: (*kind).into(),
                        xy: self.xy,
                        name: self.name.clone(),
                        alias: None,
                    }],
                    ("dup", [node]) => vec![GraphOp::DuplicateNode {
                        id: (*node).into(),
                        offset: self.offset,
                        alias: None,
                    }],
                    ("rm", [node]) => vec![GraphOp::RemoveNode {
                        id: (*node).into(),
                        splice: self.splice,
                    }],
                    ("connect", [from, to]) => vec![GraphOp::Connect {
                        from: (*from).into(),
                        to: (*to).into(),
                    }],
                    ("disconnect", [from, to]) => vec![GraphOp::Disconnect {
                        from: (*from).into(),
                        to: (*to).into(),
                    }],
                    _ => return Err(Usage),
                };
                MutateGraph { id: resolve(s)?, ops }
            }
            _ => return Err(Usage),
        })
    }

    fn plan_selector_word(&self) -> Option<&str> {
        let words: Vec<&str> = self.words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["graph", "node", _, plan, ..] => Some(*plan),
            [_, _, plan, ..] => Some(*plan),
            _ => None,
        }
    }
}

fn resolve(library: &Library, s: &str, observed: &mut Option<u64>) -> Result<u64> {
    if let Some(id) = s.strip_prefix("id:") {
        return id.parse().map_err(|_| Usage);
    }
    let explicit_name = s.strip_prefix("name:");
    let name = explicit_name.unwrap_or(s);
    let id = match (explicit_name, s) {
        (Some(_), _) => None,
        (_, "default") => Some(0),
        _ => s.parse::<u64>().ok(),
    };
    let Response::Plans(plans) = library.execute(Request::ListPlans, None, false)? else {
        unreachable!()
    };
    resolve_candidates(library, &plans, id, name, observed)
}

fn resolve_candidates(
    library: &Library,
    plans: &[Summary],
    id: Option<u64>,
    name: &str,
    observed: &mut Option<u64>,
) -> Result<u64> {
    let mut matches = plans.iter().filter(|p| p.id != 0 && p.name.as_deref() == Some(name));
    let named = matches.next();
    let numbered = match id {
        Some(id) if library.contains_id(id)? => Some(id),
        _ => None,
    };
    if matches.next().is_some() || matches!((numbered, named), (Some(id), Some(plan)) if id != plan.id) {
        return Err(PlanError::ValidationFailed(vec![
            "ambiguous plan, use id:NUMBER or name:NAME".into(),
        ])
        .into());
    }
    let selected = numbered.or_else(|| named.map(|p| p.id)).ok_or(PlanError::NotFound)?;
    // A concurrent rename after the listing must not redirect this edit.
    *observed = plans.iter().find(|p| p.id == selected).and_then(|p| p.revision);
    Ok(selected)
}

#[cfg(unix)]
fn running(dir: &Path) -> bool {
    let path = dir.join(format!(".{}.instance.lock", astarot_app_identity::APP_ID.current()));
    path.is_file()
        && std::fs::File::open(path)
            .is_ok_and(|file| matches!(file.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

#[cfg(windows)]
fn running(_: &Path) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
    };
    let name: Vec<_> = format!("{}-sim\0", astarot_app_identity::APP_ID.current())
        .encode_utf16()
        .collect();
    // SAFETY: name is NUL-terminated and the handle is closed once without acquiring it.
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            return false;
        }
        CloseHandle(handle);
        true
    }
}

fn execute(library: &Library, a: &Args, request: Request, observed: Option<u64>) -> Result<Response> {
    let source = match &request {
        Request::SavePlan { id, .. } | Request::MutateGraph { id, .. } => Some(*id),
        _ => None,
    };
    Ok(library.execute_checked(request, a.rev.or(observed), a.dry, || {
        let Some(id) = source else { return Ok(()) };
        let selector = a.plan_selector_word().ok_or(PlanError::RevisionConflict)?;
        if selector.starts_with("id:") {
            return Ok(());
        }
        let mut revision = None;
        match resolve(library, selector, &mut revision) {
            Ok(current) if id == current && observed == revision => Ok(()),
            Err(Error::Plan(PlanError::Io)) => Err(PlanError::Io),
            _ => Err(PlanError::RevisionConflict),
        }
    })?)
}

fn preset_warning(location: Option<&Path>, json_mode: bool, lang: &str) -> CliWarning {
    let message = match location {
        Some(path) => cli_text::notices::PRESET_PUBLISHED_AT.format_for(
            lang,
            &[("path", &path.display().to_string())],
        ),
        None => cli_text::notices::PRESET_PUBLISHED_UNVERIFIED
            .text_for(lang)
            .to_owned(),
    };
    if !json_mode {
        eprintln!("{message}");
    }
    CliWarning {
        code: "PresetPublished".to_owned(),
        message,
        path: location.and_then(Path::to_str).map(str::to_owned),
    }
}

fn run_plugin(a: &Args, json_mode: bool) -> Result<()> {
    if a.mode != Mode::File
        || a.dir.is_some()
        || a.rev.is_some()
        || a.dry
        || a.with_ports
        || a.splice
        || a.name.is_some()
        || a.preset.is_some()
        || a.xy.is_some()
        || a.offset.is_some()
        || a.confirm_name.is_some()
        || a.token.is_some()
        || a.expected_order.is_some()
        || a.expected_observation.is_some()
    {
        return Err(Usage);
    }
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["plugin", "init", directory] => {
            scaffold::init(Path::new(directory))?;
            if json_mode {
                let data = astarot_core::controller::live::PluginInitResponse {
                    directory: (*directory).to_owned(),
                };
                println!("{}", serde_json::to_string(&CliSuccessEnvelope::v2(data, vec![]))
                    .map_err(|_| PlanError::Io)?);
            } else {
                println!("Created dictionary plugin in {directory}");
            }
            Ok(())
        }
        ["plugin", "doctor"] => {
            let data = scaffold::doctor();
            if json_mode {
                println!("{}", serde_json::to_string(&CliSuccessEnvelope::v2(data, vec![]))
                    .map_err(|_| PlanError::Io)?);
            } else {
                println!("{}/{} cargo found: {}, rustc found: {}", data.os, data.arch, data.cargo_found, data.rustc_found);
            }
            Ok(())
        }
        ["plugin", "validate", target] => {
            let candidate = astarot_core::plugin::Candidate::validate_path(Path::new(target))
                .map_err(|err| PlanError::ValidationFailed(vec![err.to_string()]))?;
            let m = &candidate.manifest;
            let total_bytes = candidate.total_bytes();
            if json_mode {
                let data = PluginValidateResponse {
                    id: m.id.clone(),
                    version: m.version.clone(),
                    license: m.license.clone(),
                    os: m.os.clone(),
                    arch: m.arch.clone(),
                    protocol: m.protocol,
                    program: m.program.clone(),
                    sha256: candidate.sha256.clone(),
                    archive_sha256: candidate.archive_sha256.clone(),
                    nodes: m
                        .nodes
                        .iter()
                        .map(|n| PluginValidateNodeDto {
                            id: n.id.clone(),
                            name: n.name.clone(),
                            kind: n.kind.clone(),
                            param_count: n.params.len(),
                        })
                        .collect(),
                    files: m
                        .files
                        .iter()
                        .map(|f| PluginValidateFileDto {
                            path: f.path.clone(),
                            sha256: f.sha256.clone(),
                        })
                        .collect(),
                    capabilities: m
                        .capabilities
                        .iter()
                        .map(|c| c.as_str().to_owned())
                        .collect(),
                    actions: m
                        .actions
                        .iter()
                        .map(|a| PluginValidateActionDto {
                            id: a.id.clone(),
                            label: a.label.clone(),
                            vr_menu: a.vr_menu,
                        })
                        .collect(),
                    total_bytes,
                    max_package_bytes: astarot_core::plugin::MAX_PACKAGE_BYTES,
                };
                let envelope = CliSuccessEnvelope::v2(data, Vec::new());
                println!(
                    "{}",
                    serde_json::to_string(&envelope).map_err(|_| PlanError::Io)?
                );
            } else {
                let source_kind = if candidate.archive_sha256.is_some() {
                    "archive"
                } else {
                    "package"
                };
                println!(
                    "Valid plugin {source_kind}: {} {} (protocol v{}, {}/{})",
                    m.id, m.version, m.protocol, m.os, m.arch
                );
                if let Some(archive_sha) = &candidate.archive_sha256 {
                    println!("  archive sha256: {archive_sha}");
                }
                println!("  program: {} (sha256: {})", m.program, candidate.sha256);
                println!(
                    "  nodes: {}  bundled files: {}  total size: {} / {} bytes",
                    m.nodes.len(),
                    m.files.len(),
                    total_bytes,
                    astarot_core::plugin::MAX_PACKAGE_BYTES
                );
                if !m.capabilities.is_empty() {
                    let caps: Vec<&str> = m.capabilities.iter().map(|c| c.as_str()).collect();
                    println!("  capabilities: {}", caps.join(", "));
                }
                if !m.actions.is_empty() {
                    println!("  actions: {}", m.actions.len());
                }
            }
            Ok(())
        }
        ["plugin", "pack", folder, output] => {
            let packed = astarot_core::plugin::pack_archive(Path::new(folder), Path::new(output))
                .map_err(|err| PlanError::ValidationFailed(vec![err.to_string()]))?;
            let m = &packed.candidate.manifest;
            if json_mode {
                let data = PluginPackResponse {
                    id: m.id.clone(),
                    version: m.version.clone(),
                    output: (*output).to_owned(),
                    archive_bytes: packed.archive_bytes,
                    archive_sha256: packed.archive_sha256.clone(),
                    program_sha256: packed.candidate.sha256.clone(),
                    total_bytes: packed.candidate.total_bytes(),
                };
                let envelope = CliSuccessEnvelope::v2(data, Vec::new());
                println!(
                    "{}",
                    serde_json::to_string(&envelope).map_err(|_| PlanError::Io)?
                );
            } else {
                println!(
                    "Packed plugin archive: {} ({} bytes)",
                    output, packed.archive_bytes
                );
                println!("  id: {} {}  program sha256: {}", m.id, m.version, packed.candidate.sha256);
                println!("  archive sha256: {}", packed.archive_sha256);
            }
            Ok(())
        }
        _ => Err(Usage),
    }
}

#[cfg(target_os = "linux")]
const LINUX_BUNDLE: bool = match option_env!("ASTAROT_LINUX_BUNDLE") {
    Some(value) => matches!(value.as_bytes(), [b'1']),
    None => false,
};

/// Resolves the state directory matching `native/app/src/folders.rs` without mutating disk.
fn resolve_state_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir.to_path_buf());
    }
    if let Some(env_dir) = astarot_app_identity::env::CONFIG_DIR.value_os() {
        return Ok(PathBuf::from(env_dir));
    }
    #[cfg(target_os = "linux")]
    if LINUX_BUNDLE {
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        if let Some(base) = base {
            let folder = astarot_app_identity::LINUX_FOLDER;
            let current = base.join(folder.current());
            let legacy = base.join(folder.legacy);
            if legacy.exists() && !current.join(astarot_core::storage::linux::RECORD).exists() {
                return Ok(legacy);
            }
            return Ok(current);
        }
    }
    Ok(env::current_exe()
        .map_err(|_| PlanError::Io)?
        .parent()
        .ok_or(PlanError::Io)?
        .to_owned())
}

fn resolve_live_plan(
    client: &mut LiveClient,
    selector: &str,
    observed: &mut Option<u64>,
) -> Result<u64> {
    if let Some(id) = selector.strip_prefix("id:") {
        return id.parse().map_err(|_| Usage);
    }
    let explicit_name = selector.strip_prefix("name:");
    let name = explicit_name.unwrap_or(selector);
    let numeric_id = match (explicit_name, selector) {
        (Some(_), _) => None,
        (_, "default") => Some(0),
        _ => selector.parse::<u64>().ok(),
    };
    let plans = client.list_plans()?;
    let mut named_matches = plans
        .iter()
        .filter(|p| p.id != 0 && p.name.as_deref() == Some(name));
    let named = named_matches.next();
    let numbered = numeric_id.filter(|id| plans.iter().any(|p| p.id == *id));
    if named_matches.next().is_some()
        || matches!((numbered, named), (Some(id), Some(plan)) if id != plan.id)
    {
        return Err(PlanError::ValidationFailed(vec![
            "ambiguous plan, use id:NUMBER or name:NAME".into(),
        ])
        .into());
    }
    let selected = numbered
        .or_else(|| named.map(|p| p.id))
        .ok_or(PlanError::NotFound)?;
    *observed = plans
        .iter()
        .find(|p| p.id == selected)
        .and_then(|p| p.revision);
    Ok(selected)
}

fn build_graph_ops(a: &Args, words: &[&str]) -> Result<Vec<GraphOp>> {
    match words {
        ["graph", "node", sub, _plan, params @ ..] => match (*sub, params) {
            ("enable", [node_id]) => Ok(vec![GraphOp::SetNodeEnabled {
                id: (*node_id).into(),
                enabled: true,
            }]),
            ("disable", [node_id]) => Ok(vec![GraphOp::SetNodeEnabled {
                id: (*node_id).into(),
                enabled: false,
            }]),
            ("set", [node_id, pairs @ ..]) if !pairs.is_empty() => pairs
                .iter()
                .map(|pair| {
                    let (key, value) = pair.split_once('=').ok_or(Usage)?;
                    Ok(GraphOp::SetNodeSetting {
                        id: (*node_id).into(),
                        key: key.into(),
                        value: value.into(),
                    })
                })
                .collect(),
            ("clear", [node_id]) => Ok(vec![GraphOp::ClearNodeSettings {
                id: (*node_id).into(),
            }]),
            ("rename", [node_id, new_name]) => Ok(vec![GraphOp::RenameNode {
                id: (*node_id).into(),
                name: (*new_name).into(),
            }]),
            ("mv", [node_id, x, y]) => Ok(vec![GraphOp::MoveNode {
                id: (*node_id).into(),
                xy: [parse_i32_token(x)?, parse_i32_token(y)?],
            }]),
            _ => Err(Usage),
        },
        ["graph", "batch", _plan, "-"] => {
            let mut bytes = Vec::new();
            io::stdin()
                .take(262_145)
                .read_to_end(&mut bytes)
                .map_err(|_| PlanError::Io)?;
            if bytes.len() > 262_144 {
                return Err(PlanError::SizeLimitExceeded.into());
            }
            let ops: Vec<GraphOp> = serde_json::from_slice(&bytes).map_err(|e| {
                PlanError::ValidationFailed(vec![format!("invalid batch JSON: {e}")])
            })?;
            Ok(ops)
        }
        ["graph", action, _plan, params @ ..] => match (*action, params) {
            ("set", [_, ..]) => params
                .iter()
                .map(|pair| {
                    let (key, value) = pair.split_once('=').ok_or(Usage)?;
                    Ok(GraphOp::SetPlanField {
                        key: key.into(),
                        value: value.into(),
                    })
                })
                .collect(),
            ("add", [kind]) => Ok(vec![GraphOp::AddNode {
                kind: (*kind).into(),
                xy: a.xy,
                name: a.name.clone(),
                alias: None,
            }]),
            ("dup", [node]) => Ok(vec![GraphOp::DuplicateNode {
                id: (*node).into(),
                offset: a.offset,
                alias: None,
            }]),
            ("rm", [node]) => Ok(vec![GraphOp::RemoveNode {
                id: (*node).into(),
                splice: a.splice,
            }]),
            ("connect", [from, to]) => Ok(vec![GraphOp::Connect {
                from: (*from).into(),
                to: (*to).into(),
            }]),
            ("disconnect", [from, to]) => Ok(vec![GraphOp::Disconnect {
                from: (*from).into(),
                to: (*to).into(),
            }]),
            _ => Err(Usage),
        },
        _ => Err(Usage),
    }
}

fn run_live(
    a: &Args,
    directory: &Path,
    json_mode: bool,
    active_lang: &mut &'static str,
) -> Result<()> {
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    if words.is_empty() {
        return Err(Usage);
    }

    // Validate argument shapes before connecting so bad usage exits 2 even when app is offline.
    enum LiveCommandKind {
        Watch,
        Status,
        Start(LiveFeature),
        VoiceMute,
        VoiceUnmute(String),
        ListPlans,
        ShowPlan(String),
        ValidatePlanOrFile(String),
        ValidateGraphStdin,
        SavePlan { plan: String, name: String },
        ExportPreset { plan: String, preset: PathBuf },
        ImportPreset { preset: PathBuf, name: String },
        ApplyWorkflow(String),
        DeleteWorkflow { plan: String, expected_rev: u64, confirm_name: String },
        UndoDelete(String),
        Reorder { ids: Vec<u64>, expected_order: Vec<u64> },
        GetGraph { plan: String, with_ports: bool },
        MutateGraph { plan: String, ops: Vec<GraphOp> },
    }

    let check_unused = |allow_rev: bool,
                        allow_dry: bool,
                        allow_name: bool,
                        allow_preset: bool,
                        allow_with_ports: bool,
                        allow_splice: bool,
                        allow_xy: bool,
                        allow_offset: bool,
                        allow_confirm: bool,
                        allow_token: bool,
                        allow_order: bool,
                        allow_obs: bool|
     -> Result<()> {
        if (!allow_rev && a.rev.is_some())
            || (!allow_dry && a.dry)
            || (!allow_name && a.name.is_some())
            || (!allow_preset && a.preset.is_some())
            || (!allow_with_ports && a.with_ports)
            || (!allow_splice && a.splice)
            || (!allow_xy && a.xy.is_some())
            || (!allow_offset && a.offset.is_some())
            || (!allow_confirm && a.confirm_name.is_some())
            || (!allow_token && a.token.is_some())
            || (!allow_order && a.expected_order.is_some())
            || (!allow_obs && a.expected_observation.is_some())
        {
            return Err(Usage);
        }
        Ok(())
    };

    let cmd = match words.as_slice() {
        ["live", "mcp"] if !json_mode => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            return mcp::serve(directory).map_err(Error::from);
        }
        ["live", "status"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::Status
        }
        ["live", "watch"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::Watch
        }
        ["live", "start", target] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            let feature = LiveFeature::parse(target).ok_or(Usage)?;
            LiveCommandKind::Start(feature)
        }
        ["live", "voice", "mute"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::VoiceMute
        }
        ["live", "voice", "unmute"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, true)?;
            let obs = a.expected_observation.clone().ok_or(Usage)?;
            LiveCommandKind::VoiceUnmute(obs)
        }
        ["plan", "list"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ListPlans
        }
        ["plan", "show", plan] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ShowPlan((*plan).to_owned())
        }
        ["plan", "validate", target] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ValidatePlanOrFile((*target).to_owned())
        }
        ["plan", "save", plan] => match (&a.name, &a.preset) {
            (Some(name), None) => {
                check_unused(true, true, true, false, false, false, false, false, false, false, false, false)?;
                LiveCommandKind::SavePlan {
                    plan: (*plan).to_owned(),
                    name: name.clone(),
                }
            }
            (None, Some(preset)) => {
                check_unused(true, true, false, true, false, false, false, false, false, false, false, false)?;
                LiveCommandKind::ExportPreset {
                    plan: (*plan).to_owned(),
                    preset: preset.clone(),
                }
            }
            _ => return Err(Usage),
        },
        ["plan", "apply"] => {
            check_unused(false, true, true, true, false, false, false, false, false, false, false, false)?;
            let preset = a.preset.clone().ok_or(Usage)?;
            LiveCommandKind::ImportPreset {
                preset,
                name: a.name.clone().unwrap_or_else(|| "Imported".into()),
            }
        }
        ["plan", "apply", plan] => {
            check_unused(true, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ApplyWorkflow((*plan).to_owned())
        }
        ["plan", "rm", plan] => {
            check_unused(true, true, false, false, false, false, false, false, true, false, false, false)?;
            let expected_rev = a.rev.ok_or(Usage)?;
            let confirm_name = a.confirm_name.clone().ok_or(Usage)?;
            LiveCommandKind::DeleteWorkflow {
                plan: (*plan).to_owned(),
                expected_rev,
                confirm_name,
            }
        }
        ["plan", "undo-delete"] => {
            check_unused(false, false, false, false, false, false, false, false, false, true, false, false)?;
            let token = a.token.clone().ok_or(Usage)?;
            LiveCommandKind::UndoDelete(token)
        }
        ["plan", "undo-delete", positional_token] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::UndoDelete((*positional_token).to_owned())
        }
        ["plan", "reorder", ids @ ..] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, true, false)?;
            let expected_order = a.expected_order.clone().ok_or(Usage)?;
            let parsed_ids = ids
                .iter()
                .map(|raw| raw.strip_prefix("id:").unwrap_or(raw).parse::<u64>().map_err(|_| Usage))
                .collect::<Result<Vec<u64>>>()?;
            LiveCommandKind::Reorder {
                ids: parsed_ids,
                expected_order,
            }
        }
        ["graph", "json", plan] => {
            check_unused(false, false, false, false, true, false, false, false, false, false, false, false)?;
            LiveCommandKind::GetGraph {
                plan: (*plan).to_owned(),
                with_ports: a.with_ports,
            }
        }
        ["graph", "validate", "-"] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ValidateGraphStdin
        }
        ["graph", "validate", target] => {
            check_unused(false, false, false, false, false, false, false, false, false, false, false, false)?;
            LiveCommandKind::ValidatePlanOrFile((*target).to_owned())
        }
        ["graph", "node", _, plan, ..] => {
            check_unused(true, true, false, false, false, false, false, false, false, false, false, false)?;
            let ops = build_graph_ops(a, &words)?;
            LiveCommandKind::MutateGraph {
                plan: (*plan).to_owned(),
                ops,
            }
        }
        ["graph", action, plan, ..] => {
            let allow_xy = *action == "add";
            let allow_name = *action == "add";
            let allow_offset = *action == "dup";
            let allow_splice = *action == "rm";
            check_unused(
                true,
                true,
                allow_name,
                false,
                false,
                allow_splice,
                allow_xy,
                allow_offset,
                false,
                false,
                false,
                false,
            )?;
            let ops = build_graph_ops(a, &words)?;
            LiveCommandKind::MutateGraph {
                plan: (*plan).to_owned(),
                ops,
            }
        }
        _ => return Err(Usage),
    };

    // Connect over OS-native IPC; never falls back to file mode.
    let mut client = LiveClient::connect(directory)?;
    if a.lang.is_none()
        && let Some(ui_lang) = client.handshake().ui_language.as_deref()
        && !ui_lang.trim().is_empty()
    {
        *active_lang = astarot_core::config::infer_linux_ui_language(Some(ui_lang), None);
    }

    if matches!(cmd, LiveCommandKind::Watch) {
        return client
            .watch(|event| {
                let line = if json_mode {
                    let envelope = CliSuccessEnvelope::v2(event, Vec::new());
                    serde_json::to_string(&envelope).map_err(|_| PlanError::Io)?
                } else {
                    serde_json::to_string(&event).map_err(|_| PlanError::Io)?
                };
                let mut stdout = io::stdout().lock();
                writeln!(stdout, "{line}").map_err(|_| PlanError::Io)?;
                stdout.flush().map_err(|_| PlanError::Io)?;
                Ok(true)
            })
            .map_err(Error::from);
    }

    let mut export_target: Option<PathBuf> = None;
    let mut is_list_plans = false;

    let live_req = match cmd {
        LiveCommandKind::Watch => unreachable!(),
        LiveCommandKind::Status => LiveRequest::Status,
        LiveCommandKind::Start(feature) => LiveRequest::StartFeature { feature },
        LiveCommandKind::VoiceMute => LiveRequest::MuteVoice,
        LiveCommandKind::VoiceUnmute(expected_observation) => LiveRequest::UnmuteVoice {
            expected_observation,
        },
        LiveCommandKind::ListPlans => {
            is_list_plans = true;
            LiveRequest::ListPlans
        }
        LiveCommandKind::ShowPlan(plan) => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::GetPlan { id }
        }
        LiveCommandKind::ValidateGraphStdin => {
            let mut bytes = Vec::new();
            io::stdin()
                .take(65537)
                .read_to_end(&mut bytes)
                .map_err(|_| PlanError::Io)?;
            LiveRequest::ValidateDocument { bytes, graph: true }
        }
        LiveCommandKind::ValidatePlanOrFile(target) => {
            if let Some(path) = target.strip_prefix("file:") {
                LiveRequest::ValidateDocument {
                    bytes: graph::read_document(Path::new(path))?,
                    graph: false,
                }
            } else {
                let mut observed = None;
                match resolve_live_plan(&mut client, &target, &mut observed) {
                    Ok(id) => LiveRequest::ValidatePlan { id },
                    Err(Error::Plan(PlanError::NotFound))
                        if !target.starts_with("name:")
                            && (Path::new(&target).is_file()
                                || target.ends_with(".json")
                                || target.contains(std::path::is_separator)) =>
                    {
                        LiveRequest::ValidateDocument {
                            bytes: graph::read_document(Path::new(&target))?,
                            graph: false,
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }
        LiveCommandKind::SavePlan { plan, name } => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::SavePlan {
                id,
                name,
                expected_rev: a.rev.or(observed),
                dry_run: a.dry,
            }
        }
        LiveCommandKind::ExportPreset { plan, preset } => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            export_target = Some(preset);
            LiveRequest::ExportPreset {
                id,
                expected_rev: a.rev.or(observed),
            }
        }
        LiveCommandKind::ImportPreset { preset, name } => LiveRequest::ImportPreset {
            bytes: graph::read_document(&preset)?,
            name,
            dry_run: a.dry,
        },
        LiveCommandKind::ApplyWorkflow(plan) => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::ApplyWorkflow {
                id,
                expected_rev: a.rev,
            }
        }
        LiveCommandKind::DeleteWorkflow {
            plan,
            expected_rev,
            confirm_name,
        } => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::DeleteWorkflow {
                id,
                expected_rev,
                confirm_name,
                dry_run: a.dry,
            }
        }
        LiveCommandKind::UndoDelete(token) => LiveRequest::UndoDeleteWorkflow { token },
        LiveCommandKind::Reorder {
            ids,
            expected_order,
        } => LiveRequest::ReorderWorkflows {
            ids,
            expected_order,
        },
        LiveCommandKind::GetGraph { plan, with_ports } => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::GetGraph { id, with_ports }
        }
        LiveCommandKind::MutateGraph { plan, ops } => {
            let mut observed = None;
            let id = resolve_live_plan(&mut client, &plan, &mut observed)?;
            LiveRequest::MutateGraph {
                id,
                ops,
                expected_rev: a.rev.or(observed),
                dry_run: a.dry,
            }
        }
    };

    let response = client.request(live_req)?;
    let mut warnings: Vec<CliWarning> = Vec::new();
    if let Some(preset_path) = export_target {
        let LiveResponse::Preset(preset) = &response else {
            return Err(PlanError::ProtocolMismatch.into());
        };
        if let graph::PresetLocation::Changed(location) =
            graph::write_preset_document(&preset_path, preset, a.dry)?
        {
            warnings.push(preset_warning(location.as_deref(), json_mode, active_lang));
        }
    }

    let text = if json_mode {
        let envelope = CliSuccessEnvelope::v2(response, warnings);
        serde_json::to_string(&envelope).map_err(|_| PlanError::Io)?
    } else if is_list_plans
        && let LiveResponse::Plans(rows) = &response
    {
        format_plan_table(rows)
    } else {
        serde_json::to_string_pretty(&response).map_err(|_| PlanError::Io)?
    };
    writeln!(io::stdout(), "{text}").map_err(|_| PlanError::Io)?;
    Ok(())
}

fn format_plan_table(rows: &[Summary]) -> String {
    let mut text = String::from("ID\tREV\tSCHEMA\tSTATUS\tNAME");
    for row in rows {
        let status = if row.broken {
            "broken"
        } else if row.unresolved {
            "unresolved"
        } else {
            "ok"
        };
        text.push_str(&format!(
            "\n{}\t{}\t{}\t{}\t{}",
            row.id,
            row.revision.unwrap_or_default(),
            row.schema.unwrap_or_default(),
            status,
            row.name.as_deref().unwrap_or_default()
        ));
    }
    text
}

fn run(args: Vec<String>, json_mode: bool, active_lang: &mut &'static str) -> Result<()> {
    let a = Args::parse(args)?;
    if let Some(lang) = a.lang {
        *active_lang = lang;
    }
    if a.help {
        println!("{}", cli_text::HELP.text_for(active_lang));
        return Ok(());
    }
    if a.words.first().map(String::as_str) == Some("plugin") {
        return run_plugin(&a, json_mode);
    }
    let directory = resolve_state_dir(a.dir.as_deref())?;
    if a.mode == Mode::Live {
        return run_live(&a, &directory, json_mode, active_lang);
    }
    if a.confirm_name.is_some()
        || a.token.is_some()
        || a.expected_order.is_some()
        || a.expected_observation.is_some()
    {
        return Err(Usage);
    }
    let library = Library { directory: &directory };
    let mut observed = None;
    let request = a.request(&library, &mut observed)?;
    let export = matches!(request, Request::ExportPreset(_));
    let update = matches!(
        request,
        Request::MutateGraph { .. } | Request::SavePlan { .. } | Request::ImportPreset { .. }
    );
    if a.rev.is_some() && !update && !export {
        return Err(Usage);
    }
    if let (Some(expected), Some(actual)) = (a.rev, observed)
        && expected != actual
    {
        return Err(PlanError::RevisionConflict.into());
    }
    let response = execute(&library, &a, request, observed)?;
    let mut warnings: Vec<CliWarning> = Vec::new();
    if export
        && let Response::Preset(preset) = &response
        && let graph::PresetLocation::Changed(location) =
            graph::write_preset_document(a.preset.as_deref().ok_or(Usage)?, preset, a.dry)?
    {
        warnings.push(preset_warning(location.as_deref(), json_mode, active_lang));
    }
    if update && !a.dry {
        let saved_doc = match &response {
            Response::WorkflowWrite(write) => Some(&write.document),
            _ => None,
        };
        if let Some(doc) = saved_doc
            && library.saved_provider_matches_document(doc) == Some(false)
        {
            eprintln!("{}", cli_text::notices::ENGINE_DIFFERS.text_for(active_lang));
        }
        if running(&directory) {
            eprintln!("{}", cli_text::notices::RUNNING_REAPPLY.text_for(active_lang));
        } else {
            eprintln!("{}", cli_text::notices::MAYBE_RUNNING_REAPPLY.text_for(active_lang));
        }
    }
    let text = if json_mode {
        let envelope = CliSuccessEnvelope::v2(response, warnings);
        serde_json::to_string(&envelope).map_err(|_| PlanError::Io)?
    } else if let Response::Plans(rows) = response {
        format_plan_table(&rows)
    } else {
        serde_json::to_string_pretty(&response).map_err(|_| PlanError::Io)?
    };
    writeln!(io::stdout(), "{text}").map_err(|_| PlanError::Io)?;
    Ok(())
}

fn main() -> ExitCode {
    let Ok(args) = env::args_os()
        .skip(1)
        .map(|v| v.into_string())
        .collect::<std::result::Result<Vec<_>, _>>()
    else {
        return Usage.report(false, detect_system_language());
    };
    let json_mode = args.iter().any(|s| s == "--json");
    let mut active_lang = preselect_language(&args);
    match run(args, json_mode, &mut active_lang) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(json_mode, active_lang),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_openable_id_missing_from_the_listing_still_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        for name in ["one", "1"] {
            library
                .execute(
                    Request::SavePlan {
                        id: 0,
                        name: name.into(),
                    },
                    None,
                    false,
                )
                .unwrap();
        }
        let Response::Plans(mut plans) = library.execute(Request::ListPlans, None, false).unwrap() else {
            unreachable!()
        };
        plans.retain(|plan| plan.id != 1);
        let mut observed = None;
        assert!(matches!(
            resolve_candidates(&library, &plans, Some(1), "1", &mut observed),
            Err(Error::Plan(PlanError::ValidationFailed(_)))
        ));
        assert_eq!(resolve_candidates(&library, &plans, Some(1), "01", &mut observed).unwrap(), 1);
        assert_eq!(resolve_candidates(&library, &plans, None, "1", &mut observed).unwrap(), 2);
        assert_eq!(observed, Some(1));
    }

    #[test]
    fn another_plan_claiming_the_name_blocks_the_pending_edit() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        for name in ["other", "target", "target"] {
            library
                .execute(
                    Request::SavePlan {
                        id: 0,
                        name: name.into(),
                    },
                    None,
                    false,
                )
                .unwrap();
        }
        let list = || {
            let Response::Plans(rows) = library.execute(Request::ListPlans, None, false).unwrap() else {
                unreachable!()
            };
            rows
        };
        let mut rows = list();
        let rename = |id, name: &str| Request::MutateGraph {
            id,
            ops: vec![GraphOp::SetPlanField {
                key: "plan.name".into(),
                value: name.into(),
            }],
        };
        library.execute(rename(1, "target"), None, false).unwrap();
        library.execute(rename(3, "other"), None, false).unwrap();
        rows.truncate(2);
        rows.extend(list().into_iter().skip(2));
        let args = Args::parse(
            ["graph", "set", "name:target", "plan.name=changed"]
                .map(String::from)
                .to_vec(),
        )
        .unwrap();
        let mut observed = None;
        let selected = resolve_candidates(&library, &rows, None, "target", &mut observed).unwrap();
        let request = rename(selected, "changed");
        let result = execute(&library, &args, request, observed);
        assert!(matches!(result, Err(Error::Plan(PlanError::RevisionConflict))), "{result:?}");
        let Response::Plan(plan) =
            library.execute(Request::GetPlan(2), None, false).unwrap()
        else {
            panic!()
        };
        let Some(astarot_core::controller::live::StoredWorkflowDocument::Schema3(doc)) =
            plan.document
        else {
            panic!()
        };
        assert_eq!(doc.name, "target");
        assert_eq!(doc.revision, 1);
        let explicit = Args::parse(
            ["graph", "set", "id:2", "plan.name=changed"]
                .map(String::from)
                .to_vec(),
        )
        .unwrap();
        let request = explicit.request(&library, &mut None).unwrap();
        execute(&library, &explicit, request, None).unwrap();
    }

    #[test]
    fn published_warning_only_reports_a_verified_path() {
        let warning = preset_warning(Some(Path::new("moved/demo.json")), true, "en");
        assert_eq!(warning.code, "PresetPublished");
        assert_eq!(warning.path.as_deref(), Some("moved/demo.json"));
        assert_eq!(preset_warning(None, true, "en").path, None);
    }

    #[test]
    fn plugin_validate_accepts_valid_package_and_rejects_undeclared_mismatch_and_secret_schema() {
        let dir = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        let dict = b"vrchat\tVRChat\n";
        let dict_hash = "57099702c35dd85cd1039eaf42fac7a0227a27052fcece97606a19766cbaefda";
        std::fs::write(dir.path().join("data/dict.tsv"), dict).unwrap();
        std::fs::write(dir.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let manifest = json!({
            "id": "org.example.cli_check",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{
                "id": "n1",
                "name": "Check",
                "kind": "text.final",
                "params": [{"key": "prefix", "label": "Prefix", "type": "string", "default": "[A] "}]
            }],
            "files": [{"path": "data/dict.tsv", "sha256": dict_hash}]
        });
        std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();

        let folder = dir.path().to_str().unwrap().to_owned();
        let mut lang = "en";
        assert!(run(vec!["plugin".into(), "validate".into(), folder.clone()], false, &mut lang).is_ok());
        assert!(run(vec!["plugin".into(), "validate".into(), folder.clone()], true, &mut lang).is_ok());

        // Undeclared file fails validation with exit 3 (ValidationFailed).
        std::fs::write(dir.path().join("extra.txt"), b"x").unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true, &mut lang).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(ref msgs)) if msgs[0].contains("undeclared")));
        std::fs::remove_file(dir.path().join("extra.txt")).unwrap();

        // Hash mismatch fails validation.
        std::fs::write(dir.path().join("data/dict.tsv"), b"other").unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true, &mut lang).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(ref msgs)) if msgs[0].contains("SHA-256 mismatch")));
        std::fs::write(dir.path().join("data/dict.tsv"), dict).unwrap();

        // Secret parameter type fails validation.
        let mut bad = manifest;
        bad["nodes"][0]["params"] = json!([{"key": "k", "label": "K", "type": "secret", "default": ""}]);
        std::fs::write(dir.path().join("plugin.json"), bad.to_string()).unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true, &mut lang).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(_))));

        // Usage error on missing folder argument or disallowed flags.
        assert!(matches!(run(vec!["plugin".into(), "validate".into()], false, &mut lang), Err(Error::Usage)));
        assert!(matches!(
            run(vec!["--dry-run".into(), "plugin".into(), "validate".into(), folder], false, &mut lang),
            Err(Error::Usage)
        ));
    }

    #[test]
    fn plugin_pack_creates_archive_and_validate_verifies_it() {
        let dir = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        let dict = b"vrchat\tVRChat\n";
        let dict_hash = "57099702c35dd85cd1039eaf42fac7a0227a27052fcece97606a19766cbaefda";
        std::fs::write(dir.path().join("data/dict.tsv"), dict).unwrap();
        std::fs::write(dir.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();
        let manifest = json!({
            "id": "org.example.cli_pack",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [{"id": "n1", "name": "Pack", "kind": "text.final"}],
            "files": [{"path": "data/dict.tsv", "sha256": dict_hash}]
        });
        std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();

        let archive = out_dir.path().join("cli-pack.astarot-plugin");
        let folder_str = dir.path().to_str().unwrap().to_owned();
        let archive_str = archive.to_str().unwrap().to_owned();
        let mut lang = "en";

        assert!(run(vec!["plugin".into(), "pack".into(), folder_str.clone(), archive_str.clone()], false, &mut lang).is_ok());
        assert!(archive.is_file());
        assert!(run(vec!["plugin".into(), "validate".into(), archive_str.clone()], false, &mut lang).is_ok());
        assert!(run(vec!["plugin".into(), "validate".into(), archive_str.clone()], true, &mut lang).is_ok());

        // Bad output extension fails with ValidationFailed (exit 3).
        let bad_out = out_dir.path().join("cli-pack.zip").to_str().unwrap().to_owned();
        let err = run(vec!["plugin".into(), "pack".into(), folder_str, bad_out], true, &mut lang).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(ref msgs)) if msgs[0].contains(".astarot-plugin")));

        // Missing output argument is a usage error (exit 2).
        assert!(matches!(run(vec!["plugin".into(), "pack".into(), archive_str], false, &mut lang), Err(Error::Usage)));
    }
}
