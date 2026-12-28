//! The files of the page, which are part of the program.

use super::page;
use axum::{Router, routing::get};

macro_rules! files {
    ($($name:literal)*) => {
        &[$((concat!("/", $name), include_bytes!(concat!("../web/", $name)))),*]
    };
}

/// Address and content. Everything in `web` is here, except tests and the licence of the typeface.
const FILES: &[(&str, &[u8])] = files! {
    "agents-ask.mjs"
    "agents-data.mjs"
    "agents-file.mjs"
    "agents-folders.mjs"
    "agents-lines.mjs"
    "agents-list.mjs"
    "agents-maker.mjs"
    "agents-stream.mjs"
    "agents-words.mjs"
    "agents.css"
    "agents.mjs"
    "archivo.woff2"
    "base.css"
    "chat-blank.mjs"
    "chat-box.mjs"
    "chat-files.mjs"
    "chat-model.mjs"
    "chat-offers.mjs"
    "chat-run.mjs"
    "chat-settings.mjs"
    "chat-tree.mjs"
    "chat-turn.mjs"
    "chat.css"
    "chat.mjs"
    "core.mjs"
    "figure.mjs"
    "icon.svg"
    "logic.mjs"
    "markdown-code.mjs"
    "markdown-view.mjs"
    "markdown.css"
    "markdown.mjs"
    "models-computers.mjs"
    "models-fit.mjs"
    "models-list.mjs"
    "models-table.mjs"
    "models.css"
    "models.mjs"
    "pictures-kept.mjs"
    "pictures-large.mjs"
    "pictures-logic.mjs"
    "pictures-queue.mjs"
    "pictures-wall.mjs"
    "pictures.css"
    "pictures.mjs"
    "programs-answer.mjs"
    "programs-bench.mjs"
    "programs-json.mjs"
    "programs-snippets.mjs"
    "programs-tasks.mjs"
    "programs.css"
    "programs.mjs"
    "shell-find.mjs"
    "shell-first.mjs"
    "shell-list.mjs"
    "shell-logic.mjs"
    "shell-settings.mjs"
    "shell-theme.mjs"
    "shell.css"
    "shell.mjs"
    "store.mjs"
};

const INDEX: &str = include_str!("../web/index.html");

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("css") => "text/css; charset=utf-8",
        Some("mjs") => "text/javascript; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    let index = Router::new().route("/", get(async || page("text/html; charset=utf-8", INDEX)));
    FILES.iter().fold(index, |all, (path, content)| {
        all.route(path, get(move || async move { page(kind(path), *content) }))
    })
}

/// Whether an address is part of the page. The page and its files are the same for everyone and hold no
/// secret, so they are open without a key. The page asks for the key and sends it with everything else.
/// There is no cookie, so a browser never sends the key for another page.
pub fn is_open(path: &str) -> bool {
    path == "/" || FILES.iter().any(|(name, _)| *name == path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, fs};

    fn texts() -> Vec<(&'static str, &'static str)> {
        let files = FILES.iter().filter(|(name, _)| !name.ends_with(".woff2"));
        let files = files.map(|(name, bytes)| (*name, str::from_utf8(bytes).unwrap()));
        files.chain([("/", INDEX)]).collect()
    }

    /// Every `"/name.css"`, `'./name.mjs'` or `(/name.woff2)` in a text, as `/name.ext`.
    fn names_in(text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (at, _) in text.match_indices('/') {
            let before = text[..at].strip_suffix('.').unwrap_or(&text[..at]);
            let name: String = text[at + 1..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            let known = [".css", ".mjs", ".svg", ".woff2"].iter().any(|e| name.ends_with(e));
            if known && before.ends_with(['"', '\'', '`', '(']) {
                out.insert(format!("/{name}"));
            }
        }
        out
    }

    #[test]
    fn every_file_that_the_page_names_is_served() {
        let found = names_in(r#"import "/a.mjs"; import("./b-c.mjs") url(/d.woff2) see e.mjs "x/f.css""#);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["/a.mjs", "/b-c.mjs", "/d.woff2"]);
        for (file, text) in texts() {
            for name in names_in(text) {
                assert!(is_open(&name), "{file} names {name}, which is not in FILES");
            }
        }
    }

    /// The parts of the page are loaded by a name that is put together, so the names say too little.
    #[test]
    fn everything_in_the_folder_is_served_except_tests() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/web");
        let there: BTreeSet<String> = fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".test.mjs") && !["test.mjs", "archivo-licence.txt"].contains(&&**n))
            .map(|n| if n == "index.html" { "/".into() } else { format!("/{n}") })
            .collect();
        let served = FILES.iter().map(|(name, _)| name.to_string()).chain(["/".into()]).collect();
        assert_eq!(there, served, "FILES has to list what is in {folder}");
    }

    /// Rules that keep the text of a model from becoming part of the page.
    #[test]
    fn the_page_never_uses_text_as_html() {
        for (file, text) in texts() {
            for unsafe_way in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval("] {
                // A comment may name what is not allowed.
                let code = text.lines().filter(|l| !l.trim_start().starts_with(['/', '*']));
                assert!(!code.into_iter().any(|l| l.contains(unsafe_way)), "{file}: {unsafe_way}");
            }
        }
        assert!(!INDEX.contains("style=") && !INDEX.contains("<style") && !INDEX.contains(" onclick="));
    }

    #[test]
    fn nothing_is_loaded_from_other_hosts() {
        for (file, text) in texts() {
            for (at, _) in text.match_indices("://") {
                let start = text[..at].rfind(|c: char| !c.is_ascii_alphabetic()).map_or(0, |i| i + 1);
                let line = text[start..].lines().next().unwrap_or_default();
                let own = ["http://127.0.0.1", "http://localhost", "http://www.w3.org/2000/svg"];
                // An example of a link for people is text. What loads something is one of these.
                let before = text[..start].trim_end_matches(['"', '\'', '`', ' ']);
                let loads = ["src=", "href=", "url(", "import(", "from", "fetch(", "import"];
                let loads = loads.iter().any(|l| before.ends_with(l));
                assert!(!loads || own.iter().any(|o| line.starts_with(o)), "{file}: {line}");
            }
        }
    }
}
