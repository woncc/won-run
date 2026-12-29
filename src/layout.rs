use crate::{
    model::{Ini, Item},
    search::{Scope, split_query},
};

pub const DEFAULT_SKIN: &str =
    "[SkinValues]\nResultLayout=auto\nListItems=6\nListRowHeight=29\nListFontSize=15\nFontSize=20";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultLayout {
    Classic,
    Compact,
    Paths,
    Auto,
}

impl ResultLayout {
    pub fn from_skin(skin: &Ini) -> Self {
        let value = skin.at("skinvalues", "resultlayout");
        if value.eq_ignore_ascii_case("auto") {
            Self::Auto
        } else if value.eq_ignore_ascii_case("compact") {
            Self::Compact
        } else if value.eq_ignore_ascii_case("paths") {
            Self::Paths
        } else {
            Self::Classic
        }
    }

    pub fn stacked(self, path: bool, tall_enough: bool) -> bool {
        match self {
            Self::Auto => path,
            Self::Paths => tall_enough,
            Self::Classic | Self::Compact => false,
        }
    }
}

pub fn is_web_link(path: &str) -> bool {
    path.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

// An executable found by file search is a path. A shortcut registered as an
// application is a command, even if both point to the same executable.
pub fn path_row(item: &Item) -> bool {
    item.from_everything && !item.path.is_empty() && !is_web_link(&item.path)
}

pub fn expand_results(query: &str, first: Option<&Item>) -> bool {
    match split_query(query).0 {
        Scope::Files | Scope::Dirs => true,
        Scope::Apps | Scope::Commands => false,
        Scope::All => first.is_some_and(path_row),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str) -> Item {
        Item {
            from_everything: true,
            ..Item::file(path)
        }
    }

    #[test]
    fn auto_uses_the_hit_source_even_for_tall_application_rows() {
        let skin = Ini::parse("[SkinValues]\nResultLayout = AuTo\nListRowHeight=60");
        let layout = ResultLayout::from_skin(&skin);
        let file = hit(r"C:\Tools\Editor.exe");
        let app = Item::file(&file.path);
        assert!(!layout.stacked(path_row(&app), true));
        assert!(layout.stacked(path_row(&file), true));
        assert!(path_row(&hit(r"\\server\share\文件")));
        assert!(!path_row(&hit("")));
    }

    #[test]
    fn pasted_links_stay_on_one_line() {
        for url in [
            "http://demo.test",
            "https://demo.test/a",
            "HtTpS://demo.test",
        ] {
            let link = hit(url);
            assert!(!path_row(&link));
            assert!(!expand_results(url, Some(&link)));
        }
    }

    #[test]
    fn explicit_scopes_override_the_first_hit_and_drive_letters_are_paths() {
        let file = hit(r"D:\Docs\report.pdf");
        let app = Item::file("report.exe");
        for query in ["e:", " F: report ", "d:docs"] {
            assert!(expand_results(query, None));
        }
        for query in ["a:report", "C: report"] {
            assert!(!expand_results(query, Some(&file)));
        }
        for query in ["report", r"D:\Docs", "e:/Docs"] {
            assert!(!expand_results(query, None));
            assert!(!expand_results(query, Some(&app)));
            assert!(expand_results(query, Some(&file)));
        }
    }

    #[test]
    fn shipped_skins_and_legacy_fallback() {
        use ResultLayout::*;
        for (source, layout) in [
            (DEFAULT_SKIN, Auto),
            (include_str!("../resources/skins/Compact.skn"), Compact),
            (include_str!("../resources/skins/Ink.skn"), Compact),
            (include_str!("../resources/skins/Paths.skn"), Paths),
            ("[SkinValues]\nListItems=5", Classic),
            ("[SkinValues]\nResultLayout=unknown", Classic),
        ] {
            assert_eq!(ResultLayout::from_skin(&Ini::parse(source)), layout);
        }
        assert!(Paths.stacked(false, true));
        assert!(!Paths.stacked(true, false));
        assert!(!Compact.stacked(true, true));
    }
}
