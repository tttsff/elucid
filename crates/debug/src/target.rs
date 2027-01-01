//! What a debug session launches: the current file, a package.json script or
//! a test command. Everything is resolved inside the open project.

use crate::DebugError;
use crate::adapter::{NodeRuntime, find_program};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const SCRIPT_EXTENSIONS: [&str; 6] = ["js", "mjs", "cjs", "ts", "mts", "cts"];
const TYPESCRIPT_EXTENSIONS: [&str; 3] = ["ts", "mts", "cts"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchTarget {
    pub label: String,
    pub cwd: PathBuf,
    /// DAP launch configuration without `type` and `request`.
    pub configuration: Value,
}

/// Whether the debugger can run this project-relative file, and why not.
pub fn file_support(path: &str) -> Option<&'static str> {
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if SCRIPT_EXTENSIONS.contains(&extension.as_str()) {
        None
    } else {
        Some("The debugger runs JavaScript and TypeScript files.")
    }
}

pub fn file_target(
    project_root: &Path,
    relative: &str,
    node: &NodeRuntime,
) -> Result<LaunchTarget, DebugError> {
    if let Some(reason) = file_support(relative) {
        return Err(DebugError::Unsupported(reason.to_owned()));
    }
    let program = project_file(project_root, relative)?;
    let cwd = program
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.to_path_buf());
    let mut configuration = base_configuration(&program, &cwd, node);
    if is_typescript(&program) && !node.runs_typescript() {
        let tsx = find_tsx(project_root, &cwd).ok_or_else(|| {
            DebugError::Unsupported(format!(
                "Node.js {} cannot run TypeScript directly. Use Node.js 22.18 or newer, or install tsx in the project.",
                node.version
            ))
        })?;
        configuration["runtimeArgs"] = json!(["--import", tsx.display().to_string()]);
    }
    Ok(LaunchTarget {
        label: relative.to_owned(),
        cwd,
        configuration,
    })
}

/// A `package.json` script, started through the project's package manager so
/// the script runs the way `npm run` would. js-debug follows the Node
/// processes the script starts.
pub fn script_target(
    project_root: &Path,
    script: &str,
    node: &NodeRuntime,
) -> Result<LaunchTarget, DebugError> {
    if script.is_empty()
        || !script.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '-' | '.')
        })
    {
        return Err(DebugError::Unsupported(
            "That script name cannot be started.".to_owned(),
        ));
    }
    let manifest = project_root.join("package.json");
    let text = std::fs::read_to_string(&manifest)
        .map_err(|_| DebugError::Unsupported("The project has no package.json.".to_owned()))?;
    let package: Value = serde_json::from_str(&text)
        .map_err(|_| DebugError::Unsupported("package.json is not valid JSON.".to_owned()))?;
    if package
        .get("scripts")
        .and_then(|scripts| scripts.get(script))
        .and_then(Value::as_str)
        .is_none()
    {
        return Err(DebugError::Unsupported(format!(
            "package.json has no script named '{script}'."
        )));
    }
    let manager = package_manager(project_root);
    let program = find_program(manager).ok_or_else(|| {
        DebugError::Unsupported(format!(
            "{manager} was not found. Install it and start Elucid from an environment where it is on PATH."
        ))
    })?;
    let mut configuration = base_configuration(&program, project_root, node);
    configuration["runtimeExecutable"] = json!(program.display().to_string());
    configuration["runtimeArgs"] = json!(["run", script]);
    configuration["program"] = json!(program.display().to_string());
    configuration["console"] = json!("internalConsole");
    Ok(LaunchTarget {
        label: format!("{manager} run {script}"),
        cwd: project_root.to_path_buf(),
        configuration,
    })
}

/// A command the test service already planned, run under the debugger.
pub fn command_target(
    program: &Path,
    args: &[String],
    cwd: &Path,
    node: &NodeRuntime,
    label: &str,
) -> Result<LaunchTarget, DebugError> {
    let program = resolve_command(program, cwd)?;
    let mut configuration = base_configuration(&program, cwd, node);
    configuration["args"] = json!(args);
    // Vitest runs test files in worker processes. Without this the
    // breakpoint is set in the parent and never hit.
    configuration["autoAttachChildProcesses"] = json!(true);
    Ok(LaunchTarget {
        label: label.to_owned(),
        cwd: cwd.to_path_buf(),
        configuration,
    })
}

fn base_configuration(program: &Path, cwd: &Path, node: &NodeRuntime) -> Value {
    json!({
        "name": program.file_name().and_then(|name| name.to_str()).unwrap_or("debug"),
        "program": program.display().to_string(),
        "cwd": cwd.display().to_string(),
        "runtimeExecutable": node.program.display().to_string(),
        "console": "internalConsole",
        "outputCapture": "std",
        "stopOnEntry": false,
        "sourceMaps": true,
        "resolveSourceMapLocations": ["**", "!**/node_modules/**"],
        "skipFiles": ["<node_internals>/**"],
    })
}

fn project_file(project_root: &Path, relative: &str) -> Result<PathBuf, DebugError> {
    if relative.is_empty() || Path::new(relative).is_absolute() {
        return Err(DebugError::Unsupported(
            "The file must be inside the open project.".to_owned(),
        ));
    }
    let root = project_root
        .canonicalize()
        .map_err(|error| DebugError::Start(error.to_string()))?;
    let path = root.join(relative);
    let path = path.canonicalize().map_err(|_| {
        DebugError::Unsupported(format!("{relative} was not found in the project."))
    })?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err(DebugError::Unsupported(
            "The file must be inside the open project.".to_owned(),
        ));
    }
    Ok(path)
}

fn is_typescript(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            TYPESCRIPT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        })
}

fn find_tsx(project_root: &Path, start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(directory) = current {
        let candidate = directory
            .join("node_modules")
            .join("tsx")
            .join("dist")
            .join("loader.mjs");
        if candidate.is_file() {
            return Some(candidate);
        }
        if directory == project_root {
            break;
        }
        current = directory.parent();
    }
    None
}

fn package_manager(root: &Path) -> &'static str {
    if root.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if root.join("yarn.lock").is_file() {
        "yarn"
    } else {
        "npm"
    }
}

/// `.bin` shims are shell scripts. js-debug needs the JavaScript entry, so a
/// shim is followed to the package's own file when that is possible.
fn resolve_command(program: &Path, cwd: &Path) -> Result<PathBuf, DebugError> {
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        cwd.join(program)
    };
    if let Some(entry) = javascript_entry(&program) {
        return Ok(entry);
    }
    if program.is_file() {
        return Ok(program);
    }
    Err(DebugError::Unsupported(format!(
        "{} was not found.",
        program.display()
    )))
}

fn javascript_entry(program: &Path) -> Option<PathBuf> {
    let name = program.file_name()?.to_str()?;
    let bin = program.parent()?;
    if bin.file_name()?.to_str()? != ".bin" {
        return None;
    }
    let modules = bin.parent()?;
    let package = modules.join(name);
    let manifest = std::fs::read_to_string(package.join("package.json")).ok()?;
    let manifest: Value = serde_json::from_str(&manifest).ok()?;
    let relative = match manifest.get("bin") {
        Some(Value::String(path)) => path.clone(),
        Some(Value::Object(entries)) => entries
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)?,
        _ => manifest.get("main").and_then(Value::as_str)?.to_owned(),
    };
    let entry = package.join(relative);
    entry.is_file().then_some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> NodeRuntime {
        NodeRuntime {
            program: PathBuf::from("/usr/bin/node"),
            version: "v24.0.0".to_owned(),
            major: 24,
            minor: 0,
        }
    }

    #[test]
    fn only_javascript_and_typescript_files_are_supported() {
        assert!(file_support("src/app.ts").is_none());
        assert!(file_support("src/app.mjs").is_none());
        assert!(file_support("src/main.rs").is_some());
        assert!(file_support("README.md").is_some());
    }

    #[test]
    fn a_file_outside_the_project_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("app.js"), "console.log(1)\n").unwrap();
        std::fs::write(dir.path().join("outside.js"), "console.log(1)\n").unwrap();
        let error = file_target(&project, "../outside.js", &node()).unwrap_err();
        assert!(error.to_string().contains("inside the open project"));
        let target = file_target(&project, "app.js", &node()).unwrap();
        assert_eq!(target.configuration["console"], "internalConsole");
        assert!(
            target.configuration["program"]
                .as_str()
                .unwrap()
                .ends_with("app.js")
        );
    }

    #[test]
    fn script_names_that_could_be_shell_syntax_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"dev":"node app.js"}}"#,
        )
        .unwrap();
        let error = script_target(dir.path(), "dev; rm -rf /", &node()).unwrap_err();
        assert!(error.to_string().contains("cannot be started"));
        let error = script_target(dir.path(), "missing", &node()).unwrap_err();
        assert!(error.to_string().contains("no script named"));
    }
}
