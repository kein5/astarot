//! Command-line workflow editor and live controller for ASTAROT (`astarot-cli-1`).
use astarot_core::controller::messages::plan::graph::{
    self, GraphOp, Library, PlanError, Request, Response, Summary,
};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const SCHEMA_VERSION: &str = "astarot-cli-1";

const HELP: &str = r#"astarot-cli [--config-dir DIR] [--mode file|live] [--json] [--dry-run] [--expected-rev N]
  plan list | show PLAN | validate PLAN_OR_FILE
  plan save PLAN (--name NAME | --preset FILE.json)
  plan apply --preset FILE.json [--name NAME]
  plan apply PLAN (live mode only)
  graph json PLAN [--with-ports]
  graph validate PLAN_OR_STDIN
  graph add PLAN KIND [--xy X,Y] [--name NAME]
  graph dup PLAN NODE_ID [--offset DX,DY]
  graph rm PLAN NODE_ID [--splice]
  graph connect PLAN FROM:PORT TO:PORT
  graph disconnect PLAN FROM:PORT TO:PORT
  graph node enable|disable PLAN NODE_ID
  graph node set PLAN NODE_ID KEY=VALUE ...
  graph node clear PLAN NODE_ID
  graph node rename PLAN NODE_ID NAME
  graph node mv PLAN NODE_ID X Y
  graph set PLAN KEY=VALUE ...
  graph batch PLAN -
  plugin validate FOLDER
PLAN is default, an ID or a unique name. Resolve conflicts with id:2, name:2,
id:0 (the default) or name:default. Use file:PATH to validate a file explicitly.
Use - for Schema 3 graph JSON or batch ops JSON array on stdin. Before applying
a saved plan, match the translation engine on its selected tab to the app.
Exit codes: 0 success, 2 usage, 3 invalid input/plan/policy, 4 conflict,
5 live unavailable/disabled/denied/busy, 6 timeout or I/O error."#;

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
    fn report(self, json_mode: bool) -> ExitCode {
        use PlanError::*;
        let (status, code, message, details) = match self {
            Usage => (
                2,
                "Usage",
                "Invalid arguments. Run astarot-cli --help.".to_owned(),
                Value::Null,
            ),
            Error::Plan(e) => match e {
                NotFound => (3, "NotFound", "No such plan.".to_owned(), Value::Null),
                RevisionConflict => (
                    4,
                    "RevisionConflict",
                    "The plan or its name changed. Check plan list before retrying.".to_owned(),
                    Value::Null,
                ),
                EditorDirty => (
                    4,
                    "EditorDirty",
                    "The workflow has unsaved edits in the app. Save or discard them first.".to_owned(),
                    Value::Null,
                ),
                OutputExists => (4, "OutputExists", "Choose a new preset file.".to_owned(), Value::Null),
                UnresolvedNodes => (
                    3,
                    "UnresolvedNodes",
                    "Unknown or invalid plan. The original is read-only.".to_owned(),
                    Value::Null,
                ),
                ValidationFailed(issues) => (3, "ValidationFailed", "Validation failed.".to_owned(), json!(issues)),
                GraphEditError(reason) => (3, "GraphEditError", reason.clone(), json!({"reason": reason})),
                ConsentRequired(reason) => (
                    3,
                    "ConsentRequired",
                    "Consent must be confirmed in the app before enabling this node.".to_owned(),
                    json!({"reason": reason}),
                ),
                SizeLimitExceeded => (
                    3,
                    "SizeLimitExceeded",
                    "The document exceeds 64 KiB.".to_owned(),
                    Value::Null,
                ),
                PolicyDenied => (
                    3,
                    "PolicyDenied",
                    "Operation refused by policy. First run plan save default --name <name>.".to_owned(),
                    Value::Null,
                ),
                LiveUnavailable => (
                    5,
                    "LiveUnavailable",
                    "Live mode is unavailable. Enable live CLI in ASTAROT or use --mode file.".to_owned(),
                    Value::Null,
                ),
                LiveDisabled => (
                    5,
                    "LiveDisabled",
                    "Live CLI is disabled in ASTAROT settings.".to_owned(),
                    Value::Null,
                ),
                CapabilityDenied(cap) => (
                    5,
                    "CapabilityDenied",
                    "This live operation is not allowed by current ASTAROT settings.".to_owned(),
                    json!({"capability": cap}),
                ),
                ProtocolMismatch => (
                    5,
                    "ProtocolMismatch",
                    "CLI protocol version does not match the running ASTAROT instance.".to_owned(),
                    Value::Null,
                ),
                WorkflowBusy(reasons) => (
                    5,
                    "WorkflowBusy",
                    "A feature is running. Stop it in the app before switching workflows.".to_owned(),
                    json!({"reasons": reasons}),
                ),
                LockTimeout => (
                    6,
                    "LockTimeout",
                    "Timed out waiting for the settings lock. Retry the save.".to_owned(),
                    Value::Null,
                ),
                Timeout => (6, "Timeout", "Operation timed out.".to_owned(), Value::Null),
                Io => (6, "Io", "Cannot read or write the requested file.".to_owned(), Value::Null),
            },
        };
        if json_mode {
            let _ = writeln!(
                io::stdout(),
                "{}",
                json!({
                    "ok": false,
                    "schema": SCHEMA_VERSION,
                    "error": {
                        "code": code,
                        "message": message,
                        "details": details,
                    }
                })
            );
        } else {
            eprintln!("{code}: {message}");
            if let Some(issues) = details.as_array() {
                for issue in issues {
                    eprintln!("{issue}");
                }
            }
        }
        ExitCode::from(status)
    }
}

#[derive(Default)]
struct Args {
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

impl Args {
    fn parse(args: Vec<String>) -> Result<Self> {
        let mut a = Self::default();
        let mut iter = args.into_iter().peekable();
        let mut mode = None;
        while let Some(arg) = iter.next() {
            let mut value = || iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage);
            match arg.as_str() {
                "--config-dir" => once(&mut a.dir, value()?.into())?,
                "--expected-rev" => once(&mut a.rev, value()?.parse().map_err(|_| Usage)?)?,
                "--name" => once(&mut a.name, value()?)?,
                "--preset" => once(&mut a.preset, value()?.into())?,
                "--xy" => once(&mut a.xy, parse_pair(&value()?)?)?,
                "--offset" => once(&mut a.offset, parse_pair(&value()?)?)?,
                "--help" | "-h" => a.help = true,
                "--with-ports" => a.with_ports = true,
                "--splice" => a.splice = true,
                "--dry-run" => a.dry = true,
                "--json" => (),
                "--mode" => once(&mut mode, value()?)?,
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
        match mode.as_deref() {
            None | Some("file") => Ok(a),
            Some("live") => Err(PlanError::LiveUnavailable.into()),
            _ => Err(Usage),
        }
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

fn preset_warning(location: Option<&Path>, json_mode: bool) -> Value {
    let message = match location {
        Some(path) => format!("Preset published at {}. The destination changed.", path.display()),
        None => "Preset published. Its current location could not be verified.".into(),
    };
    if !json_mode {
        eprintln!("{message}");
    }
    json!({"code":"PresetPublished","message":message,"path":location.and_then(Path::to_str)})
}

fn run_plugin(a: &Args, json_mode: bool) -> Result<()> {
    if a.dir.is_some()
        || a.rev.is_some()
        || a.dry
        || a.with_ports
        || a.splice
        || a.name.is_some()
        || a.preset.is_some()
        || a.xy.is_some()
        || a.offset.is_some()
    {
        return Err(Usage);
    }
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    let ["plugin", "validate", folder] = words.as_slice() else {
        return Err(Usage);
    };
    let candidate = astarot_core::plugin::Candidate::validate_folder(Path::new(folder))
        .map_err(|err| PlanError::ValidationFailed(vec![err.to_string()]))?;
    let m = &candidate.manifest;
    let total_bytes = candidate.total_bytes();
    if json_mode {
        let nodes: Vec<Value> = m
            .nodes
            .iter()
            .map(|n| {
                json!({
                    "id": n.id,
                    "name": n.name,
                    "kind": n.kind,
                    "paramCount": n.params.len(),
                })
            })
            .collect();
        let files: Vec<Value> = m
            .files
            .iter()
            .map(|f| json!({"path": f.path, "sha256": f.sha256}))
            .collect();
        println!(
            "{}",
            json!({
                "ok": true,
                "schema": SCHEMA_VERSION,
                "data": {
                    "id": m.id,
                    "version": m.version,
                    "license": m.license,
                    "os": m.os,
                    "arch": m.arch,
                    "protocol": m.protocol,
                    "program": m.program,
                    "sha256": candidate.sha256,
                    "nodes": nodes,
                    "files": files,
                    "totalBytes": total_bytes,
                    "maxPackageBytes": astarot_core::plugin::MAX_PACKAGE_BYTES,
                }
            })
        );
    } else {
        println!(
            "Valid plugin package: {} {} (protocol v{}, {}/{})",
            m.id, m.version, m.protocol, m.os, m.arch
        );
        println!("  program: {} (sha256: {})", m.program, candidate.sha256);
        println!(
            "  nodes: {}  bundled files: {}  total size: {} / {} bytes",
            m.nodes.len(),
            m.files.len(),
            total_bytes,
            astarot_core::plugin::MAX_PACKAGE_BYTES
        );
    }
    Ok(())
}

fn run(args: Vec<String>, json_mode: bool) -> Result<()> {
    let a = Args::parse(args)?;
    if a.help {
        println!("{HELP}");
        return Ok(());
    }
    if a.words.first().map(String::as_str) == Some("plugin") {
        return run_plugin(&a, json_mode);
    }
    let directory = match a
        .dir
        .clone()
        .or_else(|| astarot_app_identity::env::CONFIG_DIR.value_os().map(PathBuf::from))
    {
        Some(path) => path,
        None => env::current_exe()
            .map_err(|_| PlanError::Io)?
            .parent()
            .ok_or(PlanError::Io)?
            .to_owned(),
    };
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
    let mut warnings: Vec<Value> = Vec::new();
    if export
        && let Response::Document(data) = &response
        && let graph::PresetLocation::Changed(location) =
            graph::write_preset(a.preset.as_deref().ok_or(Usage)?, data, a.dry)?
    {
        warnings.push(preset_warning(location.as_deref(), json_mode));
    }
    if update && !a.dry {
        if let Response::Document(data) = &response
            && library.saved_provider_matches(data) == Some(false)
        {
            eprintln!(
                "Saved. The translation engine differs. Match it on the selected tab in ASTAROT before applying this plan."
            );
        }
        if running(&directory) {
            eprintln!(
                "ASTAROT is running. Reopen the plan list, match the selected tab's translation engine and reapply the plan."
            );
        } else {
            eprintln!("If ASTAROT is running, reopen the plan list and reapply the plan.");
        }
    }
    let text = if json_mode {
        let mut result = json!({"ok": true, "schema": SCHEMA_VERSION, "data": response});
        if !warnings.is_empty() {
            result["warnings"] = json!(warnings);
        }
        result.to_string()
    } else if let Response::Plans(rows) = response {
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
                row.name.unwrap_or_default()
            ));
        }
        text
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
        return Usage.report(false);
    };
    let json_mode = args.iter().any(|s| s == "--json");
    match run(args, json_mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(json_mode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let Response::Document(plan) = library.execute(Request::GetPlan(2), None, false).unwrap() else {
            panic!()
        };
        assert_eq!(plan["name"], "target");
        assert_eq!(plan["revision"], 1);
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
        let warning = preset_warning(Some(Path::new("moved/demo.json")), true);
        assert_eq!(warning["code"], "PresetPublished");
        assert_eq!(warning["path"], "moved/demo.json");
        assert_eq!(preset_warning(None, true)["path"], Value::Null);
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
        assert!(run(vec!["plugin".into(), "validate".into(), folder.clone()], false).is_ok());
        assert!(run(vec!["plugin".into(), "validate".into(), folder.clone()], true).is_ok());

        // Undeclared file fails validation with exit 3 (ValidationFailed).
        std::fs::write(dir.path().join("extra.txt"), b"x").unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(ref msgs)) if msgs[0].contains("undeclared")));
        std::fs::remove_file(dir.path().join("extra.txt")).unwrap();

        // Hash mismatch fails validation.
        std::fs::write(dir.path().join("data/dict.tsv"), b"other").unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(ref msgs)) if msgs[0].contains("SHA-256 mismatch")));
        std::fs::write(dir.path().join("data/dict.tsv"), dict).unwrap();

        // Secret parameter type fails validation.
        let mut bad = manifest;
        bad["nodes"][0]["params"] = json!([{"key": "k", "label": "K", "type": "secret", "default": ""}]);
        std::fs::write(dir.path().join("plugin.json"), bad.to_string()).unwrap();
        let err = run(vec!["plugin".into(), "validate".into(), folder.clone()], true).unwrap_err();
        assert!(matches!(err, Error::Plan(PlanError::ValidationFailed(_))));

        // Usage error on missing folder argument or disallowed flags.
        assert!(matches!(run(vec!["plugin".into(), "validate".into()], false), Err(Error::Usage)));
        assert!(matches!(
            run(vec!["--dry-run".into(), "plugin".into(), "validate".into(), folder], false),
            Err(Error::Usage)
        ));
    }
}
