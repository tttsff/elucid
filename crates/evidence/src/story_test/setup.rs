use super::StoryTestRunner;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct TestSetup {
    pub package_root: PathBuf,
    pub relative_root: String,
    pub runners: Vec<StoryTestRunner>,
    pub default_runner: StoryTestRunner,
    pub test_dir: String,
    pub suffix: String,
    pub language: String,
    pub base_url: Option<String>,
    pub test_id_attribute: String,
    pub port: Option<u16>,
    pub has_playwright: bool,
    pub notes: Vec<String>,
}

pub fn detect_test_setup(
    project_root: &Path,
    source_paths: &[String],
    port: Option<u16>,
) -> TestSetup {
    let package_root = nearest_package(project_root, source_paths);
    let relative_root = package_root
        .strip_prefix(project_root)
        .ok()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .filter(|path| !path.is_empty())
        .unwrap_or_default();
    let package = read_json(&package_root.join("package.json"));
    let deps = dependency_names(package.as_ref());
    let playwright_config = find_named(
        &package_root,
        &[
            "playwright.config.ts",
            "playwright.config.js",
            "playwright.config.mjs",
            "playwright.config.cjs",
        ],
    );
    let playwright_text = playwright_config
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    let has_playwright_test = deps.iter().any(|name| name == "@playwright/test");
    let has_playwright = has_playwright_test || playwright_config.is_some();
    let has_vitest = deps.iter().any(|name| name == "vitest")
        || find_named(
            &package_root,
            &["vitest.config.ts", "vitest.config.js", "vitest.config.mts"],
        )
        .is_some();
    let has_jest = deps.iter().any(|name| name == "jest")
        || find_named(
            &package_root,
            &[
                "jest.config.js",
                "jest.config.ts",
                "jest.config.cjs",
                "jest.config.mjs",
            ],
        )
        .is_some();
    let has_pytest = project_root.join("pytest.ini").is_file()
        || project_root.join("conftest.py").is_file()
        || fs::read_to_string(project_root.join("pyproject.toml"))
            .ok()
            .is_some_and(|text| text.contains("[tool.pytest") || text.contains("pytest"));
    let python_only =
        package.is_none() && (has_pytest || project_root.join("pyproject.toml").is_file());

    let mut runners = Vec::new();
    if has_playwright_test || has_playwright {
        runners.push(StoryTestRunner::Playwright);
    }
    if has_vitest {
        runners.push(StoryTestRunner::Vitest);
    }
    if has_jest {
        runners.push(StoryTestRunner::Jest);
    }
    if has_pytest {
        runners.push(StoryTestRunner::Pytest);
    }
    if runners.is_empty() {
        if python_only {
            runners.push(StoryTestRunner::Pytest);
        } else {
            runners.push(StoryTestRunner::NodeTest);
        }
    } else if !runners.contains(&StoryTestRunner::NodeTest) && !python_only {
        runners.push(StoryTestRunner::NodeTest);
    }

    let default_runner = if has_playwright_test || playwright_config.is_some() {
        StoryTestRunner::Playwright
    } else if has_vitest {
        StoryTestRunner::Vitest
    } else if has_jest {
        StoryTestRunner::Jest
    } else if python_only || (has_pytest && package.is_none()) {
        StoryTestRunner::Pytest
    } else {
        StoryTestRunner::NodeTest
    };

    let test_dir = config_string(&playwright_text, "testDir")
        .map(|value| value.trim_matches(['\'', '"', '.', '/']).to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| existing_test_dir(&package_root))
        .unwrap_or_else(|| "tests".to_owned());
    let suffix = detect_suffix(&package_root, &test_dir);
    let language = if package_root.join("tsconfig.json").is_file() {
        "ts".to_owned()
    } else {
        "js".to_owned()
    };
    let base_url = config_string(&playwright_text, "baseURL");
    let test_id_attribute = config_string(&playwright_text, "testIdAttribute")
        .unwrap_or_else(|| "data-testid".to_owned());
    let mut notes = Vec::new();
    if !has_playwright_test {
        notes.push(
            "This project does not list @playwright/test. Add it before running a browser test."
                .to_owned(),
        );
    }
    if base_url.is_none() {
        if let Some(port) = port {
            notes.push(format!(
                "No Playwright baseURL was found. The test uses process.env.BASE_URL or http://localhost:{port}."
            ));
        } else {
            notes.push(
                "No Playwright baseURL or run-plan port was found. The test uses process.env.BASE_URL or http://localhost:3000."
                    .to_owned(),
            );
        }
    }

    TestSetup {
        package_root,
        relative_root,
        runners,
        default_runner,
        test_dir,
        suffix,
        language,
        base_url,
        test_id_attribute,
        port,
        has_playwright: has_playwright_test,
        notes,
    }
}

impl TestSetup {
    pub fn join(&self, relative: &str) -> String {
        if self.relative_root.is_empty() {
            relative.to_owned()
        } else {
            format!("{}/{}", self.relative_root, relative)
        }
    }
}

fn nearest_package(project_root: &Path, source_paths: &[String]) -> PathBuf {
    for source in source_paths {
        let mut current = project_root.join(source);
        if current.is_file() {
            current.pop();
        }
        while current.starts_with(project_root) {
            if current.join("package.json").is_file() {
                return current;
            }
            if !current.pop() {
                break;
            }
        }
    }
    if project_root.join("package.json").is_file() {
        return project_root.to_path_buf();
    }
    project_root.to_path_buf()
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn dependency_names(package: Option<&Value>) -> Vec<String> {
    let mut names = Vec::new();
    let Some(package) = package else {
        return names;
    };
    for key in ["dependencies", "devDependencies", "optionalDependencies"] {
        if let Some(map) = package.get(key).and_then(Value::as_object) {
            names.extend(map.keys().cloned());
        }
    }
    names
}

fn find_named(root: &Path, names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
}

fn existing_test_dir(root: &Path) -> Option<String> {
    ["tests", "test", "e2e", "src/__tests__"]
        .into_iter()
        .find(|name| root.join(name).is_dir())
        .map(str::to_owned)
}

fn detect_suffix(root: &Path, test_dir: &str) -> String {
    let dir = root.join(test_dir);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains(".spec.") {
                return ".spec".to_owned();
            }
            if name.contains(".test.") {
                return ".test".to_owned();
            }
        }
    }
    ".spec".to_owned()
}

fn config_string(source: &str, key: &str) -> Option<String> {
    let pattern = format!(r#"{key}\s*:\s*['"]([^'"]+)['"]"#);
    regex::Regex::new(&pattern)
        .ok()?
        .captures(source)
        .and_then(|captures| captures.get(1).map(|value| value.as_str().to_owned()))
}
