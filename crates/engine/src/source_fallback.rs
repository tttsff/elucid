//! Static source resolution for browser evidence that has no runtime stack.
//!
//! Browser evidence normally gets a source location from source maps or the
//! React adapter. Some projects render useful UI without hydrated client
//! components (for example server-rendered Next.js pages), and then a click or
//! a page navigation has no runtime source even though the project contains
//! the relevant code. This module adds only conservative, inferred fallbacks:
//!
//! * a Next.js navigation URL is mapped to its App Router or Pages Router page
//!   file;
//! * a visible UI click label that appears literally in one source chunk is
//!   mapped to that chunk.
//!
//! Runtime frame and adapter mappings always win. Fallback sources are labelled
//! with their own `resolved_by` value and never downgrade a direct or mapped
//! source.

use engine_code::ProjectFiles;
use engine_domain::{ActionSource, SourceRef, SourceResolution, Step, StepKind, Story};
use engine_search::fts_query;
use engine_store::Store;
use engine_ucm::UcmNodeKind;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use url::Url;

const RESOLVED_BY_NEXT_ROUTE: &str = "next-route";
const RESOLVED_BY_UI_LABEL: &str = "static-ui-label";

/// DOM targets such as an icon span often fall back to the tag name when the
/// user clicks the centre of a control. Those names are not usable source
/// labels; ignore them instead of producing arbitrary matches.
const GENERIC_TARGETS: &[&str] = &[
    "a", "button", "div", "details", "h1", "h2", "h3", "h4", "h5", "h6", "i", "img", "input",
    "label", "li", "ol", "p", "path", "select", "span", "summary", "svg", "textarea", "ul",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum RouteSegment {
    Static(String),
    Dynamic,
    CatchAll,
    OptionalCatchAll,
}

#[derive(Debug, Clone)]
struct NextRoute {
    file: String,
    segments: Vec<RouteSegment>,
}

#[derive(Debug, Default)]
struct NextRouteIndex {
    routes: Vec<NextRoute>,
}

impl NextRouteIndex {
    fn build(project: &ProjectFiles) -> Self {
        let roots = next_project_roots(project);
        let mut routes = Vec::new();
        for root in roots {
            let app_routes = route_files(project, &root, "src/app", RouterKind::App);
            if app_routes.is_empty() {
                let pages_routes = route_files(project, &root, "pages", RouterKind::Pages);
                if pages_routes.is_empty() {
                    routes.extend(route_files(project, &root, "src/pages", RouterKind::Pages));
                } else {
                    routes.extend(pages_routes);
                }
            } else {
                routes.extend(app_routes);
            }
            let root_app = route_files(project, &root, "app", RouterKind::App);
            if !root_app.is_empty() {
                routes.extend(root_app);
            }
        }
        routes.sort_by(|left, right| left.file.cmp(&right.file));
        routes.dedup_by(|left, right| left.file == right.file && left.segments == right.segments);
        Self { routes }
    }

    fn source_for_step(&self, step: &Step, project: &ProjectFiles) -> Option<SourceRef> {
        let raw = step.attributes.get("url.full").and_then(Value::as_str)?;
        let url = Url::parse(raw).ok()?;
        let segments: Vec<&str> = url
            .path_segments()
            .into_iter()
            .flatten()
            .filter(|segment| !segment.is_empty())
            .collect();
        let mut matches: Vec<(u32, u32, usize, usize, &NextRoute)> = Vec::new();
        for route in &self.routes {
            if !route_matches(&route.segments, &segments, 0) {
                continue;
            }
            let (static_count, dynamic_count, catch_all_count, required_catch_all_count) =
                route_specificity(&route.segments);
            matches.push((
                static_count,
                dynamic_count,
                catch_all_count,
                required_catch_all_count,
                route,
            ));
        }
        matches.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| right.1.cmp(&left.1))
                .then_with(|| left.2.cmp(&right.2))
                .then_with(|| right.3.cmp(&left.3))
                .then_with(|| left.4.file.cmp(&right.4.file))
        });
        let route = matches.first()?.4;
        source_for_file(project, &route.file, RESOLVED_BY_NEXT_ROUTE)
    }
}

fn route_specificity(segments: &[RouteSegment]) -> (u32, u32, usize, usize) {
    let static_count = segments
        .iter()
        .filter(|segment| matches!(segment, RouteSegment::Static(_)))
        .count() as u32;
    let dynamic_count = segments
        .iter()
        .filter(|segment| matches!(segment, RouteSegment::Dynamic))
        .count() as u32;
    let catch_all_count = segments
        .iter()
        .filter(|segment| {
            matches!(
                segment,
                RouteSegment::CatchAll | RouteSegment::OptionalCatchAll
            )
        })
        .count();
    let required_catch_all_count = segments
        .iter()
        .filter(|segment| matches!(segment, RouteSegment::CatchAll))
        .count();
    (
        static_count,
        dynamic_count,
        catch_all_count,
        required_catch_all_count,
    )
}

fn route_matches(route: &[RouteSegment], path: &[&str], route_index: usize) -> bool {
    let Some(segment) = route.get(route_index) else {
        return path.is_empty();
    };
    match segment {
        RouteSegment::Static(value) => {
            path.first().is_some_and(|item| *item == value)
                && route_matches(route, path.get(1..).unwrap_or_default(), route_index + 1)
        }
        RouteSegment::Dynamic => {
            !path.is_empty() && route_matches(route, &path[1..], route_index + 1)
        }
        RouteSegment::CatchAll => !path.is_empty(),
        RouteSegment::OptionalCatchAll => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouterKind {
    App,
    Pages,
}

fn route_files(
    project: &ProjectFiles,
    root: &str,
    directory: &str,
    kind: RouterKind,
) -> Vec<NextRoute> {
    let prefix = format!("{}/", join_relative(root, directory));
    let mut routes = Vec::new();
    for file in &project.files {
        let Some(relative) = file.relative_path.strip_prefix(&prefix) else {
            continue;
        };
        if relative.contains("node_modules/") {
            continue;
        }
        let Some(segments) = route_segments(relative, kind) else {
            continue;
        };
        routes.push(NextRoute {
            file: file.relative_path.clone(),
            segments,
        });
    }
    routes
}

fn route_segments(relative: &str, kind: RouterKind) -> Option<Vec<RouteSegment>> {
    let mut parts: Vec<&str> = relative.split('/').collect();
    let filename = parts.pop()?;
    let (stem, extension) = filename.rsplit_once('.')?;
    if !matches!(extension, "tsx" | "ts" | "jsx" | "js" | "mdx") {
        return None;
    }
    match kind {
        RouterKind::App => {
            if stem != "page" {
                return None;
            }
        }
        RouterKind::Pages => {
            if stem.starts_with('_')
                || matches!(stem, "404" | "500")
                || parts.first().is_some_and(|part| *part == "api")
            {
                return None;
            }
        }
    }
    if matches!(kind, RouterKind::Pages) && stem == "index" {
        parts.retain(|part| !part.is_empty());
    } else if matches!(kind, RouterKind::Pages) {
        parts.push(stem);
    }
    let mut segments = Vec::new();
    for part in parts {
        if part.is_empty() || part.starts_with('(') && part.ends_with(')') {
            continue;
        }
        if part.starts_with('@') {
            continue;
        }
        if let Some(inner) = part
            .strip_prefix("[[")
            .and_then(|part| part.strip_suffix("]]"))
        {
            if inner.starts_with("...") {
                segments.push(RouteSegment::OptionalCatchAll);
            }
            continue;
        }
        if let Some(inner) = part
            .strip_prefix('[')
            .and_then(|part| part.strip_suffix(']'))
        {
            if inner.starts_with("...") {
                segments.push(RouteSegment::CatchAll);
            } else {
                segments.push(RouteSegment::Dynamic);
            }
            continue;
        }
        segments.push(RouteSegment::Static(part.to_owned()));
    }
    Some(segments)
}

fn source_for_file(project: &ProjectFiles, path: &str, resolved_by: &str) -> Option<SourceRef> {
    let file = project.find_exact(path)?;
    let node = project
        .ucm
        .nodes
        .iter()
        .filter(|node| {
            node.file == path && matches!(node.kind, UcmNodeKind::Function | UcmNodeKind::Method)
        })
        .min_by_key(|node| (node.start_line, node.start_column, node.id.0.as_str()));
    let (start_line, start_column, end_line, end_column, symbol, ucm_node_id) = match node {
        Some(node) => (
            node.start_line,
            node.start_column,
            Some(node.end_line),
            Some(node.end_column),
            Some(
                node.qualified_name
                    .clone()
                    .unwrap_or_else(|| node.name.clone()),
            ),
            Some(node.id.0.clone()),
        ),
        None => (1, 1, None, None, None, None),
    };
    Some(SourceRef {
        path: path.to_owned(),
        start_line,
        start_column,
        end_line,
        end_column,
        symbol,
        language: node
            .map(|node| node.language.clone())
            .or_else(|| file.language.clone()),
        resolution: SourceResolution::Inferred,
        resolved_by: Some(resolved_by.to_owned()),
        file_hash: file.file_hash.clone(),
        ucm_node_id,
    })
}

fn next_project_roots(project: &ProjectFiles) -> BTreeSet<String> {
    let mut roots = BTreeSet::new();
    for file in &project.files {
        let path = &file.relative_path;
        if path.contains("node_modules/") || path.contains("/.next/") {
            continue;
        }
        let Some(name) = Path::new(path).file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("next.config.") {
            continue;
        }
        let parent = Path::new(path)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or_default();
        roots.insert(parent.to_owned());
    }
    if roots.is_empty() && package_has_next(project) {
        roots.insert(String::new());
    }
    roots
}

fn package_has_next(project: &ProjectFiles) -> bool {
    let Some(file) = project.find_exact("package.json") else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(project.root.join(&file.relative_path)) else {
        return false;
    };
    let Ok(package) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    ["dependencies", "devDependencies"].iter().any(|section| {
        package
            .get(section)
            .and_then(Value::as_object)
            .is_some_and(|dependencies| dependencies.contains_key("next"))
    })
}

fn join_relative(root: &str, child: &str) -> String {
    if root.is_empty() {
        child.to_owned()
    } else {
        format!("{root}/{child}")
    }
}

fn browser_action(story: &Story) -> bool {
    story
        .action
        .root_provenance
        .as_ref()
        .is_some_and(|provenance| provenance.source == ActionSource::Browser)
}

pub(crate) fn enrich_story_sources(story: &mut Story, project: &ProjectFiles, store: &Store) {
    if !browser_action(story) {
        return;
    }
    let routes = NextRouteIndex::build(project);
    for item in &mut story.steps {
        let step = &mut item.step;
        if step.source.is_some() || step.call_site.is_some() {
            continue;
        }
        let source = match step.kind {
            StepKind::Navigation => routes.source_for_step(step, project),
            StepKind::UiEvent => {
                click_label(&step.name).and_then(|label| click_label_source(project, store, label))
            }
            _ => None,
        };
        let Some(source) = source else {
            continue;
        };
        step.source_resolution = SourceResolution::Inferred;
        step.source = Some(source);
    }
}

fn click_label(name: &str) -> Option<&str> {
    let rest = name
        .strip_prefix("Click \"")
        .or_else(|| name.strip_prefix("Submit \""))?;
    rest.strip_suffix('"')
        .map(str::trim)
        .filter(|label| !label.is_empty())
}

fn click_label_source(project: &ProjectFiles, store: &Store, label: &str) -> Option<SourceRef> {
    if label.len() < 3 || GENERIC_TARGETS.contains(&label.to_ascii_lowercase().as_str()) {
        return None;
    }
    let query = fts_query(label)?;
    let hits = store.search_lexical(&project.root, &query, 40).ok()?;
    let mut function_candidates = Vec::new();
    let mut file_candidates = Vec::new();
    for hit in hits {
        let chunk = hit.chunk;
        if !is_ui_source(&chunk.path) || !chunk.body.contains(label) {
            continue;
        }
        if project.find_exact(&chunk.path).is_none() {
            continue;
        }
        let Some(source) = source_from_chunk(project, &chunk) else {
            continue;
        };
        if matches!(chunk.kind.as_str(), "function" | "method") {
            function_candidates.push(source);
        } else if chunk.kind == "file" {
            file_candidates.push(source);
        }
    }
    unique_candidate(function_candidates).or_else(|| unique_candidate(file_candidates))
}

fn unique_candidate(candidates: Vec<SourceRef>) -> Option<SourceRef> {
    let mut unique: Vec<SourceRef> = Vec::new();
    for candidate in candidates {
        if unique.iter().any(|existing| {
            existing.path == candidate.path && existing.start_line == candidate.start_line
        }) {
            continue;
        }
        unique.push(candidate);
    }
    if unique.len() == 1 {
        unique.into_iter().next()
    } else {
        None
    }
}

fn source_from_chunk(
    project: &ProjectFiles,
    chunk: &engine_search::SearchChunk,
) -> Option<SourceRef> {
    let file = project.find_exact(&chunk.path)?;
    let node = project.ucm.nodes.iter().find(|node| {
        node.file == chunk.path
            && node.start_line == chunk.start_line
            && matches!(node.kind, UcmNodeKind::Function | UcmNodeKind::Method)
            && chunk.symbol_name.as_deref().is_none_or(|name| {
                node.name == name || node.qualified_name.as_deref() == Some(name)
            })
    });
    Some(SourceRef {
        path: chunk.path.clone(),
        start_line: node.map_or(chunk.start_line, |node| node.start_line),
        start_column: node.map_or(1, |node| node.start_column),
        end_line: Some(node.map_or(chunk.end_line, |node| node.end_line)),
        end_column: Some(node.map_or(1, |node| node.end_column)),
        symbol: node
            .map(|node| {
                node.qualified_name
                    .clone()
                    .unwrap_or_else(|| node.name.clone())
            })
            .or_else(|| chunk.qualified_name.clone())
            .or_else(|| chunk.symbol_name.clone()),
        language: node
            .map(|node| node.language.clone())
            .or_else(|| chunk.language.clone())
            .or_else(|| file.language.clone()),
        resolution: SourceResolution::Inferred,
        resolved_by: Some(RESOLVED_BY_UI_LABEL.to_owned()),
        file_hash: file.file_hash.clone(),
        ucm_node_id: node.map(|node| node.id.0.clone()),
    })
}

fn is_ui_source(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str()),
        Some("ts" | "tsx" | "js" | "jsx" | "vue" | "svelte" | "html")
    )
}
