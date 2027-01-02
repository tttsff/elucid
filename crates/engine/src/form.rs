//! Elucid Form: local 3D modeling, preview rendering and export.
//!
//! Uses the pure-Rust polyhedral kernel and pipe language forked into
//! `crates/form-core` and `crates/form-lang`.

use base64::Engine as _;
use elucid_form_core::render::RenderMode;
use elucid_form_core::{LintOptions, LintProfile, Scene};
use elucid_form_lang::{Dialect, SPEC_PIPE, eval_script_typed};
use serde::Serialize;
use std::path::Path;

const PREVIEW_SIZE_MIN: usize = 192;
const PREVIEW_SIZE_MAX: usize = 2048;
const PREVIEW_SIZE_DEFAULT: usize = 640;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormPartView {
    pub name: String,
    pub verts: usize,
    pub faces: usize,
    pub tris: usize,
    pub watertight: bool,
    pub non_manifold_edges: usize,
    pub volume: f64,
    pub size: [f64; 3],
    pub genus: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormPreview {
    pub ok: bool,
    pub error: Option<String>,
    /// Base64-encoded PNG studio render.
    pub render_png: Option<String>,
    pub blueprint_svg: Option<String>,
    pub observation: String,
    pub stats: Option<serde_json::Value>,
    pub lint: Option<String>,
    pub warnings: Vec<String>,
    pub view: String,
    pub mode: String,
    pub parts: Vec<FormPartView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormExport {
    pub format: String,
    pub path: String,
    pub bytes: u64,
}

impl FormPreview {
    fn failure(view: &str, mode: &str, error: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(error.into()),
            render_png: None,
            blueprint_svg: None,
            observation: String::new(),
            stats: None,
            lint: None,
            warnings: Vec::new(),
            view: view.to_owned(),
            mode: mode.to_owned(),
            parts: Vec::new(),
        }
    }
}

pub fn form_reference() -> String {
    SPEC_PIPE.to_owned()
}

fn script_scene(script: &str) -> Result<(Scene, elucid_form_core::Observation), String> {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    // Scripts from the model must not read files from the computer.
    scene.allow_fs_import = false;
    scene.fs_import_root = None;
    let observation =
        eval_script_typed(&mut scene, Dialect::Pipe, script).map_err(|error| error.to_string())?;
    Ok((scene, observation))
}

fn normalize_view(view: Option<&str>) -> String {
    let candidate = view.unwrap_or("quad").trim().to_ascii_lowercase();
    match candidate.as_str() {
        "quad" | "front" | "back" | "right" | "left" | "top" | "iso" => candidate,
        _ => "quad".to_owned(),
    }
}

fn normalize_mode(mode: Option<&str>) -> RenderMode {
    mode.and_then(|value| RenderMode::parse(value).ok())
        .unwrap_or(RenderMode::Shaded)
}

fn mode_name(mode: RenderMode) -> &'static str {
    match mode {
        RenderMode::Shaded => "shaded",
        RenderMode::Section => "section",
        RenderMode::Wire => "wire",
        RenderMode::Scale => "scale",
    }
}

/// Evaluate a Form script and return a studio render, blueprint, stats and lint.
pub fn form_preview(
    script: &str,
    view: Option<&str>,
    size: Option<u32>,
    mode: Option<&str>,
) -> FormPreview {
    let view = normalize_view(view);
    let render_mode = normalize_mode(mode);
    let mode_label = mode_name(render_mode);
    let size = (size.unwrap_or(PREVIEW_SIZE_DEFAULT as u32) as usize)
        .clamp(PREVIEW_SIZE_MIN, PREVIEW_SIZE_MAX);
    if script.trim().is_empty() {
        return FormPreview::failure(&view, mode_label, "The Form script is empty.");
    }
    let (mut scene, observation) = match script_scene(script) {
        Ok(result) => result,
        Err(error) => return FormPreview::failure(&view, mode_label, error),
    };
    let render_png = scene
        .render_preview_scene_view_bytes_with_mode(size, &view, render_mode)
        .ok()
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes));
    let blueprint_svg = scene.export_blueprint_svg_scene_string().ok();
    let report = scene.lint(LintOptions::for_profile(LintProfile::General));
    let lint = report.critique_text();
    let parts = observation
        .parts
        .iter()
        .map(|(name, inv)| FormPartView {
            name: name.clone(),
            verts: inv.verts,
            faces: inv.faces,
            tris: inv.tris,
            watertight: inv.watertight,
            non_manifold_edges: inv.non_manifold_edges,
            volume: inv.volume,
            size: inv.size,
            genus: inv.genus,
        })
        .collect();
    let stats = serde_json::to_value(&observation).ok();
    let mut warnings = observation.warnings.clone();
    for warning in scene.take_warnings() {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    FormPreview {
        ok: true,
        error: None,
        render_png,
        blueprint_svg,
        observation: observation.text,
        stats,
        lint,
        warnings,
        view,
        mode: mode_label.to_owned(),
        parts,
    }
}

/// Export a Form script into `exports/<name>.<format>` inside `directory`.
pub fn form_export(
    script: &str,
    directory: &Path,
    format: &str,
    name: Option<&str>,
) -> Result<FormExport, String> {
    let format = format.trim().to_ascii_lowercase();
    let extension = match format.as_str() {
        "glb" | "gltf" | "stl" | "obj" | "3mf" | "step" | "svg" | "png" => format.clone(),
        other => {
            return Err(format!(
                "Unsupported export format '{other}'. Use glb, gltf, stl, obj, 3mf, step, svg or png."
            ));
        }
    };
    let (scene, _) = script_scene(script)?;
    let stem: String = name
        .unwrap_or("model")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    let stem = if stem.is_empty() {
        "model".to_owned()
    } else {
        stem
    };
    let directory = directory.join("exports");
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let path = directory.join(format!("{stem}.{extension}"));
    let bytes = match extension.as_str() {
        "png" => scene
            .render_preview_scene_view_bytes(960, "quad")
            .map_err(|error| error.to_string())?,
        "svg" => scene
            .export_blueprint_svg_scene_string()
            .map_err(|error| error.to_string())?
            .into_bytes(),
        _ => {
            scene
                .export_scene_path(&path)
                .map_err(|error| error.to_string())?;
            let bytes = std::fs::metadata(&path)
                .map_err(|error| error.to_string())?
                .len();
            return Ok(FormExport {
                format: extension,
                path: path.to_string_lossy().into_owned(),
                bytes,
            });
        }
    };
    std::fs::write(&path, &bytes).map_err(|error| error.to_string())?;
    Ok(FormExport {
        format: extension,
        path: path.to_string_lossy().into_owned(),
        bytes: bytes.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simple_part_previews_renders_and_exports() {
        let preview = form_preview(
            "flange = box(4, 2, 0.4) | cut(cyl(0.5, 1))",
            Some("quad"),
            Some(256),
            None,
        );
        assert!(preview.ok, "{:?}", preview.error);
        assert!(!preview.render_png.as_deref().unwrap_or_default().is_empty());
        assert!(
            preview
                .blueprint_svg
                .as_deref()
                .unwrap_or_default()
                .contains("<svg")
        );
        assert_eq!(preview.parts.len(), 1);
        assert!(preview.parts[0].watertight);
        assert!(preview.observation.contains("flange"));

        let dir = tempfile::tempdir().unwrap();
        let exported =
            form_export("flange = box(1, 1, 1)", dir.path(), "glb", Some("part")).unwrap();
        assert!(exported.path.ends_with("exports/part.glb"));
        assert_eq!(
            std::fs::metadata(&exported.path).unwrap().len(),
            exported.bytes
        );
        let stl = form_export("flange = box(1, 1, 1)", dir.path(), "stl", None).unwrap();
        assert!(stl.path.ends_with("exports/model.stl"));
        assert!(form_export("flange = box(1, 1, 1)", dir.path(), "exe", None).is_err());
    }

    #[test]
    fn bad_scripts_return_a_readable_error_and_scripts_cannot_import_files() {
        let failed = form_preview("not valid syntax !!!", None, None, None);
        assert!(!failed.ok);
        assert!(failed.error.is_some());
        let imported = form_preview("x = load(\"/etc/passwd\")", None, None, None);
        assert!(!imported.ok);
        assert!(imported.error.is_some());
    }

    #[test]
    fn the_reference_is_short_and_brand_free() {
        let reference = form_reference();
        assert!(reference.contains("box(") && reference.contains("revolve("));
        assert!(!reference.to_ascii_lowercase().contains("sculta"));
        assert!(reference.len() < 6000);
    }
}
