//! `sorello-snapshots [--out DIR] [--only PREFIX] [--list]`: renders every scene to `DIR/<name>.png` (default
//! `build/windows-snapshots` under the current directory), or lists the scene names. Rendered off screen on this
//! Mac's GPU by Rune's own renderer, from the views the app draws. The list in `scenes` is the definition of
//! "look at it": a change to anything visible is checked in these images.
#![forbid(unsafe_code)]

mod scene;
mod scenes;

use std::path::PathBuf;

use scene::{Output, Renderer};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value_of = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let out =
        value_of("--out").map_or_else(|| PathBuf::from("build/windows-snapshots"), PathBuf::from);
    let only = value_of("--only");
    let scenes = scenes::all();
    let mut names: Vec<&str> = scenes.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    if let Some(twice) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        eprintln!("two scenes are named {}", twice[0]);
        std::process::exit(2);
    }
    if args.iter().any(|a| a == "--list") {
        for scene in &scenes {
            println!("{}", scene.name);
        }
        return;
    }
    sorello_ui::theme::register_fonts();
    let mut renderer = Renderer::new();
    let mut written = 0;
    for scene in scenes.iter().filter(|s| {
        only.as_deref()
            .is_none_or(|prefix| s.name.starts_with(prefix))
    }) {
        match (scene.render)(&mut renderer) {
            Output::Image {
                width,
                height,
                rgba,
            } => {
                let path = out.join(format!("{}.png", scene.name));
                if let Err(error) = rune::render::write_png(&path, width, height, &rgba) {
                    eprintln!("{}: {error}", path.display());
                    std::process::exit(1);
                }
            }
            Output::Text(text) => {
                let path = out.join(format!("{}.txt", scene.name));
                if let Err(error) =
                    std::fs::create_dir_all(&out).and_then(|()| std::fs::write(&path, text))
                {
                    eprintln!("{}: {error}", path.display());
                    std::process::exit(1);
                }
            }
        }
        written += 1;
    }
    eprintln!("wrote {written} files to {}", out.display());
}
