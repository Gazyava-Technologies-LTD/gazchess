use super::*;
use resvg::{tiny_skia, usvg};
use std::io::Write;
use zip::{ZipWriter, write::SimpleFileOptions};

const TOML: &str =
    "[pieces]\nname = 'Мой набор'\nversion = 1\nauthor = 'Local'\nlicense = 'CC0-1.0'\n";

fn render(fragment: &str) -> Vec<u8> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60">{fragment}</svg>"#
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &Default::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(60, 60).unwrap();
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
    assert!(image.pixels().iter().filter(|p| p.alpha() > 0).count() > 60);
    image.encode_png().unwrap()
}

fn populate(folder: &Path) {
    let classic = Set::builtin("classic").unwrap();
    fs::write(folder.join("pieces.toml"), TOML).unwrap();
    for (index, key) in NAMES.iter().enumerate() {
        if index % 2 == 0 {
            fs::write(
                folder.join(format!("{key}.png")),
                render(classic.svg(index)),
            )
            .unwrap();
        } else {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">{}</svg>"#,
                classic.svg(index)
            );
            fs::write(folder.join(format!("{key}.svg")), svg).unwrap();
        }
    }
}

#[test]
fn active_installed_set_survives_the_catalog_limit() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("pieces.toml"), TOML).unwrap();
    let classic = Set::builtin("classic").unwrap();
    for (index, key) in NAMES.iter().enumerate() {
        fs::write(
            source.join(format!("{key}.svg")),
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">{}</svg>"#,
                classic.svg(index)
            ),
        )
        .unwrap();
    }
    let preview = Set::load(&source).unwrap();
    let root = dir.path().join("installed");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("junk")).unwrap();
    fs::create_dir(root.join("user-000-broken")).unwrap();
    for index in 0..130 {
        preview
            .install(&root, &format!("user-set-{index:03}"))
            .unwrap();
    }
    let mut art = crate::art::Art::default();
    crate::art::load_sets(&root, "user-set-129", &mut art);
    assert_eq!(art.sets.len(), 128);
    assert!(art.sets.contains_key("user-set-129"));
    assert!(art.sets.contains_key("user-set-000"));
    assert!(!art.sets.contains_key("user-000-broken"));
}

#[cfg(unix)]
#[test]
fn import_rejects_broken_links_and_special_piece_files() {
    let dir = tempfile::tempdir().unwrap();
    let piece = dir.path().join("wp.svg");
    std::os::unix::fs::symlink(dir.path().join("missing"), &piece).unwrap();
    assert!(Set::load(dir.path()).is_err());
    fs::remove_file(&piece).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&piece)
            .status()
            .unwrap()
            .success()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tx.send(Set::load(dir.path()).is_err()).unwrap();
    });
    assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
}

#[test]
fn all_seventy_two_builtin_pieces_are_visible_and_distinct() {
    let mut images = std::collections::HashSet::new();
    for id in ["classic", "staunton", "minimal", "pixel", "outline", "mono"] {
        let set = Set::builtin(id).unwrap();
        assert_eq!(set, Set::builtin(id).unwrap());
        for index in 0..12 {
            assert!(images.insert(render(set.svg(index))), "{id} {index}");
        }
    }
    assert!(Set::builtin("user-custom").is_none());
}

#[test]
fn png_and_svg_roundtrip_without_reopening_the_source_or_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    populate(source.path());
    let preview = Set::load(&source.path().join("pieces.toml")).unwrap();
    assert_eq!(preview.name(), "Мой набор");
    drop(source);
    let root = dir.path().join("sets");
    for invalid in ["classic", "user-/escape", "user-..", "user-", "user-a:b"] {
        assert!(preview.install(&root, invalid).is_err());
    }
    preview.install(&root, "user-test").unwrap();
    assert!(preview.install(&root, "user-test").is_err());
    let installed = Set::installed(&root.join("user-test")).unwrap();
    assert!(installed.0.files.is_empty());
    for index in 0..12 {
        assert_eq!(preview.svg(index), installed.svg(index));
        render(installed.svg(index));
    }
    assert_eq!(
        fs::read_to_string(root.join("user-test/pieces.toml")).unwrap(),
        TOML
    );
}

#[test]
fn zip_accepts_one_folder_and_rejects_traversal_links_and_extra_files() {
    let staging = tempfile::tempdir().unwrap();
    let image = render(Set::builtin("pixel").unwrap().svg(0));
    for (index, replacement) in [
        "wp.png",
        "../wp.png",
        "..\\wp.png",
        "bad/wp.png",
        "wp.exe",
        "symlink",
    ]
    .iter()
    .enumerate()
    {
        let archive = staging.path().join(format!("{index}.zip"));
        let mut writer = ZipWriter::new(fs::File::create(&archive).unwrap());
        let opt = SimpleFileOptions::default();
        writer.add_directory("kit/", opt).unwrap();
        writer.start_file("kit/pieces.toml", opt).unwrap();
        writer.write_all(TOML.as_bytes()).unwrap();
        for key in NAMES {
            let file = if key == "wp" {
                replacement.to_string()
            } else {
                format!("{key}.png")
            };
            if file == "symlink" {
                writer.add_symlink("kit/wp.png", "../outside", opt).unwrap();
            } else {
                writer.start_file(format!("kit/{file}"), opt).unwrap();
                writer.write_all(&image).unwrap();
            }
        }
        writer.finish().unwrap();
        let result = Set::load(&archive);
        assert_eq!(result.is_ok(), index == 0, "{replacement}: {result:?}");
    }
    assert!(!staging.path().join("outside").exists());
}

#[test]
fn missing_duplicate_corrupt_and_oversized_images_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    populate(path);
    fs::remove_file(path.join("wp.png")).unwrap();
    assert!(Set::load(path).is_err());
    fs::copy(path.join("wn.svg"), path.join("wn.png")).unwrap();
    assert!(Set::load(path).is_err());
    fs::rename(path.join("wn.png"), path.join("wp.png")).unwrap();
    assert!(Set::load(path).is_err());
    let mut huge = tiny_skia::Pixmap::new(1025, 2).unwrap();
    huge.fill(tiny_skia::Color::WHITE);
    fs::write(path.join("wp.png"), huge.encode_png().unwrap()).unwrap();
    assert!(Set::load(path).is_err());
    fs::write(path.join("wp.png"), vec![0; 1024 * 1024 + 1]).unwrap();
    assert!(Set::load(path).is_err());
}

#[test]
fn scripts_external_references_entities_and_hidden_content_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    populate(dir.path());
    for bad in [
        r#"<script>alert('hello')</script>"#,
        r#"<path onclick="alert(1)" d="M1 1L4 5"/>"#,
        r#"<path style="fill:u&#114;l(file:///secret)" d="M1 1H3V5Z"/>"#,
        r#"<image href="https://example.invalid/a.png"/>"#,
        r#"<use href="../other.svg#piece"/>"#,
        r#"<foreignObject/>"#,
    ] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60"><circle r="20" cx="30" cy="30"/>{bad}</svg>"#
        );
        fs::write(dir.path().join("wn.svg"), svg).unwrap();
        assert!(Set::load(dir.path()).is_err(), "{bad}");
    }
    for bad in [
        r#"<!DOCTYPE svg [<!ENTITY x "black">]><svg><rect width="20" height="20" fill="&x;"/></svg>"#,
        r#"<svg width="60" height="60"><rect width="60" height="60" opacity="0"/></svg>"#,
        r#"<svg width="2048" height="2048"><rect width="50" height="50"/></svg>"#,
    ] {
        fs::write(dir.path().join("wn.svg"), bad).unwrap();
        assert!(Set::load(dir.path()).is_err(), "{bad}");
    }
}

#[test]
fn invalid_manifests_do_not_create_a_set() {
    let dir = tempfile::tempdir().unwrap();
    populate(dir.path());
    for text in [
        "",
        "[pieces]\nname = ' '",
        "[pieces]\nname='Bad'\nversion=2",
        "[pieces]\nname=1",
    ] {
        fs::write(dir.path().join("pieces.toml"), text).unwrap();
        assert!(Set::load(dir.path()).is_err());
    }
}
