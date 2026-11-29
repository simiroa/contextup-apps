//! Material text: copy an existing MTL line by line, recognising only the texture paths so they
//! can be pointed at the copies next to the LODs.

use std::path::{Path, PathBuf};

use crate::mesh::{MaterialLib, TextureRef, TextureSource, Warning};

/// Add the lines of one MTL file. Textures are looked for next to the MTL, then next to the model.
pub fn parse(text: &str, mtl_dir: &Path, model_dir: &Path, lib: &mut MaterialLib, warnings: &mut Vec<Warning>) {
    for line in text.lines() {
        let line = line.trim_end();
        match split_map(line) {
            Some((prefix, path)) => {
                let written = path.trim().trim_matches('"').replace('\\', "/");
                let source = match locate(&written, &[mtl_dir, model_dir]) {
                    Some(file) => TextureSource::File(file),
                    None => {
                        let warning = Warning::MissingTexture { name: written.clone() };
                        if !warnings.contains(&warning) {
                            warnings.push(warning);
                        }
                        TextureSource::Missing
                    }
                };
                let index = lib.texture(TextureRef { written, source });
                lib.map(prefix, index);
            }
            None => lib.text(line),
        }
    }
}

/// The file a texture reference means. Exporters often write an absolute path from their own
/// computer, so the bare file name next to the model is tried as well.
pub fn locate(written: &str, dirs: &[&Path]) -> Option<PathBuf> {
    if written.is_empty() {
        return None;
    }
    let direct = dirs.iter().map(|d| d.join(written));
    let by_name = Path::new(written).file_name().into_iter().flat_map(|name| dirs.iter().map(move |d| d.join(name)));
    direct.chain(by_name).find(|p| p.is_file())
}

fn is_map_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.starts_with("map_") || matches!(key.as_str(), "bump" | "disp" | "decal" | "refl" | "norm")
}

/// Split `map_Kd -s 2 2 1 my texture.png` into `map_Kd -s 2 2 1` and `my texture.png`.
fn split_map(line: &str) -> Option<(String, &str)> {
    let tokens = tokens(line);
    let (_, key) = tokens.first()?;
    if !is_map_key(key) {
        return None;
    }
    let mut i = 1;
    while i < tokens.len() {
        let (minimum, maximum) = match tokens[i].1.to_ascii_lowercase().as_str() {
            "-blendu" | "-blendv" | "-boost" | "-texres" | "-clamp" | "-bm" | "-imfchan" | "-type" | "-cc" | "-colorspace" => (1, 1),
            "-mm" => (2, 2),
            "-o" | "-s" | "-t" => (1, 3),
            _ => break,
        };
        i += 1;
        let mut taken = 0;
        // Optional arguments are numbers; the last token is always left for the file name.
        while taken < maximum && i + 1 < tokens.len() && (taken < minimum || tokens[i].1.parse::<f64>().is_ok()) {
            i += 1;
            taken += 1;
        }
    }
    let (start, _) = tokens.get(i)?;
    Some((line[..*start].trim().to_string(), &line[*start..]))
}

/// Whitespace-separated tokens with their byte offsets.
fn tokens(line: &str) -> Vec<(usize, &str)> {
    line.split_whitespace().map(|t| (t.as_ptr() as usize - line.as_ptr() as usize, t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_options_from_the_path() {
        let split = |line: &'static str| split_map(line).map(|(a, b)| (a, b.to_string()));
        assert_eq!(split("map_Kd skin.png"), Some(("map_Kd".into(), "skin.png".into())));
        assert_eq!(split("  map_Kd my skin.png"), Some(("map_Kd".into(), "my skin.png".into())));
        assert_eq!(split("map_Bump -bm 0.5 n.png"), Some(("map_Bump -bm 0.5".into(), "n.png".into())));
        assert_eq!(split("map_Kd -s 2 2 -o 0.5 t.png"), Some(("map_Kd -s 2 2 -o 0.5".into(), "t.png".into())));
        assert_eq!(split("map_Ks -mm 0 1 -clamp on 12.png"), Some(("map_Ks -mm 0 1 -clamp on".into(), "12.png".into())));
        assert_eq!(split("map_d -o 1 2.png"), Some(("map_d -o 1".into(), "2.png".into())));
        assert_eq!(split("refl -type sphere env.hdr"), Some(("refl -type sphere".into(), "env.hdr".into())));
        assert_eq!(split("Kd 1 1 1"), None);
        assert_eq!(split("newmtl map_Kd"), None);
        assert_eq!(split("map_Kd"), None);
        assert_eq!(split(""), None);
    }

    #[test]
    fn finds_a_texture_written_with_a_foreign_absolute_path() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("skin.png"), b"x").unwrap();
        let mut lib = MaterialLib::default();
        let mut warnings = Vec::new();
        parse("newmtl a\nmap_Kd Z:\\art\\skin.png\nmap_Ks gone.png", tmp.path(), tmp.path(), &mut lib, &mut warnings);
        assert!(matches!(&lib.textures[0].source, TextureSource::File(f) if f.ends_with("skin.png")));
        assert!(matches!(lib.textures[1].source, TextureSource::Missing));
        assert_eq!(warnings, vec![Warning::MissingTexture { name: "gone.png".into() }]);
    }
}
