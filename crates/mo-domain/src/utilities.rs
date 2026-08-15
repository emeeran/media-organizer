//! Sanitizer mapping — port of `backend/domain/utilities.py` (#11).
//! The FS-mutating halves live in the app/adapters (NFR-13).

pub const SANITIZE_STYLES: &[&str] = &["lowercase", "title_case", "spaces_to_underscores"];

/// Map one filename per the chosen style (applies to stem AND extension).
/// Returns the input unchanged when the style is a no-op for it.
/// Unknown style → Err.
pub fn sanitize_filename(name: &str, style: &str) -> Result<String, String> {
    match style {
        "lowercase" => Ok(name.to_lowercase()),
        "title_case" => {
            let (stem, ext) = split_stem_ext(name);
            let new_stem: Vec<String> = stem
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(|w| {
                    let mut cs = w.chars();
                    match cs.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                        None => String::new(),
                    }
                })
                .collect();
            Ok(rejoin(&new_stem.join(" "), ext))
        }
        "spaces_to_underscores" => {
            let (stem, ext) = split_stem_ext(name);
            Ok(rejoin(&stem.replace(' ', "_"), ext))
        }
        other => Err(format!("unknown sanitize style: {other}")),
    }
}

fn split_stem_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(idx) => (&name[..idx], &name[idx + 1..]),
        None => (name, ""),
    }
}

fn rejoin(stem: &str, ext: &str) -> String {
    if ext.is_empty() {
        stem.to_string()
    } else {
        format!("{stem}.{ext}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles() {
        assert_eq!(
            sanitize_filename("My Photo.JPG", "lowercase").unwrap(),
            "my photo.jpg"
        );
        assert_eq!(
            sanitize_filename("my photo.jpg", "title_case").unwrap(),
            "My Photo.jpg"
        );
        assert_eq!(
            sanitize_filename("my photo.jpg", "spaces_to_underscores").unwrap(),
            "my_photo.jpg"
        );
        assert!(sanitize_filename("x", "bogus").is_err());
    }

    #[test]
    fn no_ext_files() {
        assert_eq!(sanitize_filename("README", "title_case").unwrap(), "README");
        assert_eq!(
            sanitize_filename("read me", "spaces_to_underscores").unwrap(),
            "read_me"
        );
    }
}
