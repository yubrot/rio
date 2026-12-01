use crate::context::Context;
use std::path::{Component, Path};

#[derive(PartialEq)]
pub struct ContextTitle {
    pub content: String,
}

impl Default for ContextTitle {
    fn default() -> Self {
        Self {
            content: String::from("~"),
        }
    }
}

// Possible options:

// - `TITLE`: terminal title via OSC sequences for setting terminal title
// - `PROGRAM`: the command the pane spawned (e.g `fish`, `zsh`, `bash`)
// - `ABSOLUTE_PATH`: working directory via OSC 7 (e.g `/Users/rapha/Documents/a/rio`)
// - `RELATIVE_PATH`: OSC 7 directory, home-relative (e.g `~/Documents/a/rio` or `…/a/psone/starpsx`)
// - `BASENAME`: last component of the OSC 7 directory (e.g `rio`)
// - `COLUMNS`: current columns
// - `LINES`: current lines

/// Shorten an absolute path for display, joined with the platform's
/// separator:
/// - Replace home directory prefix with `~`
/// - If 4+ components deep, show `…/last/three/components`
fn shorten_path(absolute: &str) -> String {
    shorten_path_with_home(absolute, dirs::home_dir().as_deref())
}

fn shorten_path_with_home(absolute: &str, home: Option<&Path>) -> String {
    let sep = std::path::MAIN_SEPARATOR_STR;
    let path = Path::new(absolute);
    let (in_home, rest) = match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => (true, rest),
        None => (false, path),
    };
    let names: Vec<_> = rest
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .collect();
    // `~` and a drive prefix (`C:`) count as a component too
    let has_head =
        in_home || matches!(rest.components().next(), Some(Component::Prefix(_)));

    if names.len() + usize::from(has_head) >= 4 {
        format!("…{sep}{}", names[names.len() - 3..].join(sep))
    } else if in_home {
        std::iter::once("~".into())
            .chain(names)
            .collect::<Vec<_>>()
            .join(sep)
    } else if cfg!(windows) {
        absolute.replace('/', sep)
    } else {
        absolute.to_string()
    }
}

/// The last component of a directory, or the whole path for a root
/// (`/`, `C:\`).
fn basename(absolute: &str) -> String {
    Path::new(absolute)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| absolute.to_string())
}

/// Whether the title has `{{ }}` variables to render; anything else is
/// shown as-is.
#[inline]
pub fn is_template(title: &str) -> bool {
    title.contains("{{")
}

#[inline]
/// Render the title template. Every variable is event-known, so this
/// NEVER inspects the foreground process: `{{ title }}` is OSC 0/2,
/// the path variables are OSC 7 (empty for shells without
/// integration), `{{ program }}` is the name of the command the pane
/// spawned, and columns/lines are the pane's own dimensions.
/// `prefetched_title` reuses the OSC title string the caller already
/// holds (a `Title` event carries it), so a `{{ title }}` render off
/// an event never locks the terminal; otherwise one lock fetches
/// title and cwd together.
pub fn update_title<T: rio_backend::event::EventListener>(
    template: &str,
    context: &Context<T>,
    prefetched_title: Option<&str>,
) -> String {
    if !is_template(template) {
        return template.to_string();
    }

    let mut new_template = template.to_owned();
    let lowered = template.to_lowercase();
    let needs_title = lowered.contains("title");
    let needs_path = lowered.contains("path") || lowered.contains("basename");
    let (terminal_title, current_directory) =
        if (needs_title && prefetched_title.is_none()) || needs_path {
            let terminal = context.terminal.lock();
            (
                match prefetched_title {
                    Some(title) => title.to_string(),
                    None => terminal.title.to_string(),
                },
                terminal.current_directory.clone(),
            )
        } else {
            (prefetched_title.unwrap_or_default().to_string(), None)
        };
    // Compiled once: titles are now rendered per OSC title change, not on
    // a 2s poll, so a per-call `Regex::new` would sit in the hot path.
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\{\{(.*?)\}\}").unwrap());
    for (to_replace_str, [variable]) in RE.captures_iter(template).map(|c| c.extract()) {
        let variables = if to_replace_str.contains("||") {
            variable.split("||").collect()
        } else {
            vec![variable]
        };

        let mut matched = false;
        for (i, scoped_variable) in variables.iter().enumerate() {
            if matched {
                break;
            }

            let var = scoped_variable.to_owned().trim().to_lowercase();
            match var.as_str() {
                "columns" => {
                    new_template = new_template
                        .replace(to_replace_str, &context.dimension.columns.to_string());
                    matched = true;
                }
                "lines" => {
                    new_template = new_template
                        .replace(to_replace_str, &context.dimension.lines.to_string());
                    matched = true;
                }
                "title" => {
                    // In case it has a fallback and title is empty
                    // or
                    // In case is the last then we need to erase variables either way
                    let is_only_one = variables.len() == 1;
                    let is_last = i == variables.len() - 1;
                    if is_only_one || is_last {
                        new_template =
                            new_template.replace(to_replace_str, &terminal_title);
                        continue;
                    }

                    if !terminal_title.is_empty() {
                        new_template =
                            new_template.replace(to_replace_str, &terminal_title);
                        matched = true;
                    }
                }
                "program" => {
                    new_template =
                        new_template.replace(to_replace_str, &context.spawned_program);
                    matched = true;
                }
                "absolute_path" | "relative_path" | "basename" => {
                    let path = current_directory
                        .as_ref()
                        .and_then(|d| d.clone().into_os_string().into_string().ok())
                        .map(|d| match var.as_str() {
                            "relative_path" => shorten_path(&d),
                            "basename" => basename(&d),
                            _ => d,
                        })
                        .unwrap_or_default();

                    let is_only_one = variables.len() == 1;
                    let is_last = i == variables.len() - 1;
                    if is_only_one || is_last {
                        new_template = new_template.replace(to_replace_str, &path);
                        continue;
                    }

                    if !path.is_empty() {
                        new_template = new_template.replace(to_replace_str, &path);
                        matched = true;
                    }
                }
                _ => {}
            }
        }
    }

    new_template
}

#[cfg(test)]
pub mod test {
    use super::*;
    use crate::context::create_mock_context;
    use crate::context::ContextDimension;
    use rio_backend::config::layout::Margin;
    use rio_backend::event::VoidListener;
    use rio_backend::event::WindowId;
    use rio_backend::sugarloaf::layout::TextDimensions;

    #[test]
    fn test_update_title() {
        let context_dimension = ContextDimension::build(
            1200.0,
            800.0,
            TextDimensions {
                scale: 2.,
                width: 18.,
                height: 9.,
            },
            rio_backend::sugarloaf::layout::CellMetrics {
                cell_width: 18,
                cell_height: 9,
                cell_baseline: 0,
                face_width: 18.0,
                face_height: 9.0,
                face_y: 0.0,
            },
            1.0,
            14.0,
            Margin::default(),
        );

        assert_eq!(context_dimension.columns, 64);
        assert_eq!(context_dimension.lines, 84);

        let rich_text_id = 0;
        let context = create_mock_context(
            VoidListener {},
            WindowId::from(0),
            rich_text_id,
            context_dimension,
        );
        assert_eq!(update_title("", &context, None), String::from(""));
        assert_eq!(
            update_title("my title, columns", &context, Some("shell")),
            String::from("my title, columns")
        );
        assert_eq!(
            update_title("{{columns}}", &context, None),
            String::from("64")
        );
        assert_eq!(
            update_title("{{COLUMNS}}", &context, None),
            String::from("64")
        );
        assert_eq!(
            update_title("{{ COLUMNS }}", &context, None),
            String::from("64")
        );
        assert_eq!(
            update_title("{{ columns }}", &context, None),
            String::from("64")
        );
        assert_eq!(
            update_title("hello {{ COLUMNS }} AbC", &context, None),
            String::from("hello 64 AbC")
        );
        assert_eq!(
            update_title("hello {{ Lines }} AbC", &context, None),
            String::from("hello 84 AbC")
        );
        assert_eq!(
            update_title("{{ columns }}x{{lines}}", &context, None),
            String::from("64x84")
        );

        assert_eq!(
            update_title("{{ title }}", &context, None),
            String::from("")
        );

        // #[cfg(unix)]
        // assert_eq!(
        //     update_title("{{path_absolute}}"), &context)
        //     String::from("")
        // );
    }

    #[test]
    fn test_update_title_with_logical_or() {
        let context_dimension = ContextDimension::build(
            1200.0,
            800.0,
            TextDimensions {
                scale: 2.,
                width: 18.,
                height: 9.,
            },
            rio_backend::sugarloaf::layout::CellMetrics {
                cell_width: 18,
                cell_height: 9,
                cell_baseline: 0,
                face_width: 18.0,
                face_height: 9.0,
                face_y: 0.0,
            },
            1.0,
            14.0,
            Margin::default(),
        );

        assert_eq!(context_dimension.columns, 64);
        assert_eq!(context_dimension.lines, 84);

        let rich_text_id = 0;
        let context = create_mock_context(
            VoidListener {},
            WindowId::from(0),
            rich_text_id,
            context_dimension,
        );
        assert_eq!(update_title("", &context, None), String::from(""));
        // Title always starts empty
        assert_eq!(update_title("{{title}}", &context, None), String::from(""));

        assert_eq!(
            update_title("{{ title || columns }}", &context, None),
            String::from("64")
        );

        assert_eq!(
            update_title("{{ title || title }}", &context, None),
            String::from("")
        );

        // let's modify title to actually be something
        {
            let mut term = context.terminal.lock();
            term.title = "Something".to_string();
        };

        assert_eq!(
            update_title("{{ title || columns }}", &context, None),
            String::from("Something")
        );

        assert_eq!(
            update_title("{{ columns || title }}", &context, None),
            String::from("64")
        );

        // Use a path that can't plausibly be $HOME on any realistic system.
        // Sandboxed builds (e.g. Void's xbps-src) often set HOME=/tmp, so a
        // literal "/tmp" here would get collapsed to "~" and break the test.
        {
            let path = std::path::PathBuf::from("/rio-sandbox-test-dir");
            let mut term = context.terminal.lock();
            term.current_directory = Some(path);
        };

        assert_eq!(
            update_title("{{ absolute_path || title }}", &context, None),
            String::from("/rio-sandbox-test-dir"),
        );

        assert_eq!(
            update_title("{{ relative_path || title }}", &context, None),
            format!("{}rio-sandbox-test-dir", std::path::MAIN_SEPARATOR),
        );

        assert_eq!(
            update_title("{{ basename || title }}", &context, None),
            String::from("rio-sandbox-test-dir"),
        );
    }

    #[test]
    fn test_update_title_program_is_spawned_command() {
        let context_dimension = ContextDimension::build(
            1200.0,
            800.0,
            TextDimensions {
                scale: 2.,
                width: 18.,
                height: 9.,
            },
            rio_backend::sugarloaf::layout::CellMetrics {
                cell_width: 18,
                cell_height: 9,
                cell_baseline: 0,
                face_width: 18.0,
                face_height: 9.0,
                face_y: 0.0,
            },
            1.0,
            14.0,
            Margin::default(),
        );

        let mut context =
            create_mock_context(VoidListener {}, WindowId::from(0), 0, context_dimension);
        context.spawned_program = "fish".to_string();

        assert_eq!(update_title("{{ program }}", &context, None), "fish");
        assert_eq!(
            update_title("{{ title || program }}", &context, None),
            "fish"
        );

        // Path variables come from OSC 7 alone: without integration
        // they render empty instead of inspecting the process.
        assert_eq!(update_title("{{ relative_path }}", &context, None), "");
        assert_eq!(update_title("{{ absolute_path }}", &context, None), "");

        // A prefetched OSC title renders without touching the terminal.
        assert_eq!(update_title("{{ title }}", &context, Some("t")), "t");
    }

    #[cfg(unix)]
    #[test]
    fn test_shorten_path() {
        // Use a path prefix that can't plausibly be $HOME to keep the test
        // deterministic in build sandboxes that set HOME=/tmp or similar.
        assert_eq!(
            shorten_path("/rio-sandbox-test-dir"),
            "/rio-sandbox-test-dir",
        );
        assert_eq!(
            shorten_path("/rio-sandbox-test-dir/sub"),
            "/rio-sandbox-test-dir/sub",
        );

        // Deep paths get truncated to last 3 components
        assert_eq!(shorten_path("/a/b/c/d/e"), "…/c/d/e");
        assert_eq!(shorten_path("/a/b/c/d"), "…/b/c/d");

        // 3 components stays as-is
        assert_eq!(shorten_path("/a/b/c"), "/a/b/c");
    }

    #[cfg(unix)]
    #[test]
    fn test_shorten_path_home() {
        let home = Some(Path::new("/home/q"));
        assert_eq!(shorten_path_with_home("/home/q", home), "~");
        assert_eq!(shorten_path_with_home("/home/q/a/b", home), "~/a/b");
        assert_eq!(shorten_path_with_home("/home/q/a/b/c", home), "…/a/b/c");
        assert_eq!(shorten_path_with_home("/", home), "/");
    }

    #[cfg(windows)]
    #[test]
    fn test_shorten_path_windows() {
        let home = Some(Path::new(r"C:\Users\q"));
        assert_eq!(shorten_path_with_home(r"C:\Users\q", home), "~");
        assert_eq!(shorten_path_with_home("C:/Users/q/a/b", home), r"~\a\b");
        assert_eq!(
            shorten_path_with_home(r"C:\Users\q\a\b\c", home),
            r"…\a\b\c"
        );
        assert_eq!(shorten_path_with_home("C:/a/b", home), r"C:\a\b");
        assert_eq!(shorten_path_with_home(r"C:\a\b\c", home), r"…\a\b\c");
        assert_eq!(shorten_path_with_home(r"C:\", home), r"C:\");
    }

    #[test]
    fn test_basename() {
        assert_eq!(basename("/a/b/rio"), "rio");
        assert_eq!(basename("/"), "/");
        #[cfg(windows)]
        {
            assert_eq!(basename(r"C:\Users\q\rio"), "rio");
            assert_eq!(basename("C:/Users/q/rio"), "rio");
            assert_eq!(basename(r"C:\"), r"C:\");
        }
    }
}
