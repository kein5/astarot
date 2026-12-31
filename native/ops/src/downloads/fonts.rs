//! Optional UI fonts use an isolated download root and the model manager's consent,
//! cancellation, staging and verification. They never enter the speech model list.
use super::catalog::{Artifact, Model};
use super::{Downloads, Error, Options, transport::Public, verification::verify_file};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const GOOGLE: &str = "66a36c8c94b1a5d992ee4e7f392fccfe4945767c";
const ADOBE: &str = "Copyright 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'";
const HOST: &str = "raw.githubusercontent.com";

pub struct Typeface {
    pub tag: &'static str,
    pub name: &'static str,
    repo: &'static str,
    revision: &'static str,
    path: &'static str,
    license: &'static str,
    copyright: &'static str,
    pub bytes: u64,
    hash: &'static str,
}

pub const FONTS: [Typeface; 5] = [
    Typeface {
        tag: "en", name: "Inter", repo: "google/fonts", revision: GOOGLE,
        path: "ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf", license: "ofl/inter/OFL.txt",
        copyright: "Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter)",
        bytes: 876576, hash: "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031",
    },
    Typeface {
        tag: "ko", name: "Pretendard", repo: "orioncactus/pretendard",
        revision: "5c41199ea0024a9e0b2cb31735265056e5472d76",
        path: "packages/pretendard/dist/public/variable/PretendardVariable.ttf", license: "LICENSE",
        copyright: "Copyright (c) 2021, Kil Hyung-jin (https://github.com/orioncactus/pretendard), with Reserved Font Name Pretendard.",
        bytes: 6739336, hash: "3090ccde0442bb347aa7685d9ba8b17436a60682df6e8f92a9a670de14056e22",
    },
    Typeface {
        tag: "ja", name: "Noto Sans JP", repo: "google/fonts", revision: GOOGLE,
        path: "ofl/notosansjp/NotoSansJP%5Bwght%5D.ttf", license: "ofl/notosansjp/OFL.txt", copyright: ADOBE,
        bytes: 9589900, hash: "c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f",
    },
    Typeface {
        tag: "zh-cn", name: "Noto Sans SC", repo: "google/fonts", revision: GOOGLE,
        path: "ofl/notosanssc/NotoSansSC%5Bwght%5D.ttf", license: "ofl/notosanssc/OFL.txt", copyright: ADOBE,
        bytes: 17772300, hash: "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da",
    },
    Typeface {
        tag: "zh-tw", name: "Noto Sans TC", repo: "google/fonts", revision: GOOGLE,
        path: "ofl/notosanstc/NotoSansTC%5Bwght%5D.ttf", license: "ofl/notosanstc/OFL.txt", copyright: ADOBE,
        bytes: 11941968, hash: "864727d210d54f2537bbe23b3a839436c3992af72de9322af5270897246bd44f",
    },
];

pub fn for_language(language: &str) -> Option<&'static Typeface> {
    let tag = language.to_ascii_lowercase().replace('_', "-");
    let mut parts = tag.split('-');
    let key = match parts.next()? {
        "zh" => match parts.next() {
            Some("hant" | "tw" | "hk" | "mo") => "zh-tw",
            _ => "zh-cn",
        },
        "ja" => "ja",
        "ko" => "ko",
        "en" | "fr" | "de" | "es" | "pt" | "it" | "nl" | "vi" | "id" | "pl" | "tr" => "en",
        _ if parts.next() == Some("latn") => "en",
        _ => return None,
    };
    FONTS.iter().find(|font| font.tag == key)
}

impl Typeface {
    pub fn entry(&self) -> Model {
        let filename = format!("{}.ttf", self.name.replace(' ', ""));
        Model {
            // A new pin invalidates the id a previous review consented to.
            id: format!("font-{}-{}", self.tag, self.revision),
            target: "font".into(), name: self.name.into(), provider: self.copyright.into(),
            repo: self.repo.into(), revision: self.revision.into(), license: "SIL Open Font License 1.1".into(),
            licenses: vec![format!("https://github.com/{}/blob/{}/{}", self.repo, self.revision, self.license)],
            notice: self.copyright.into(),
            artifacts: vec![Artifact { filename, size: self.bytes, sha256: self.hash.into(), role: "font".into(), remote: None }],
        }
    }

    pub fn verified_path(&self, data: &Path) -> Option<PathBuf> {
        let model = self.entry();
        let root = data.join("ui-fonts");
        let folder = root.join(model.id);
        let revision = folder.join(self.revision);
        for dir in [&root, &folder, &revision] {
            if !dir.symlink_metadata().ok()?.file_type().is_dir() { return None; }
        }
        let file = revision.join(&model.artifacts[0].filename);
        verify_file::<Error>(&file, self.bytes, self.hash, || Ok(())).ok()?;
        Some(file)
    }

    pub fn source(&self) -> String {
        format!("https://{HOST}/{}/{}/{}", self.repo, self.revision, self.path)
    }
}

pub(super) fn reviewed(model: &Model) -> Option<&'static Typeface> {
    FONTS.iter().find(|font| font.entry() == *model)
}

pub fn manager(data: &Path) -> Result<Downloads, Error> {
    let transport = Public { hosts: vec![HOST.to_owned()], ..Public::default() };
    Downloads::with(data.join("ui-fonts"), FONTS.iter().map(Typeface::entry).collect(), Arc::new(transport), Options::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::catalog::{artifact_url, validate_catalog};
    use serde_json::json;

    #[test]
    fn reviewed_fonts_require_consent_and_an_exact_pin() {
        let root = tempfile::tempdir().unwrap();
        let downloads = manager(root.path()).unwrap();
        for entry in downloads.entries() {
            assert_eq!(downloads.start(&json!({"id": entry.id, "consent": false, "catalog_version": downloads.catalog_version()})).unwrap_err().code(), Some("consent_required"));
            assert_eq!(downloads.start(&json!({"id": entry.id, "consent": true, "catalog_version": "stale"})).unwrap_err().code(), Some("catalog_changed"));
            assert!(artifact_url(entry, &entry.artifacts[0]).starts_with(&format!("https://{HOST}/{}/{}/", entry.repo, entry.revision)));
            let mut altered = entry.clone();
            altered.artifacts[0].size += 1;
            assert!(validate_catalog(&[altered]).is_err());
        }
        assert!(!downloads.root().exists());
    }

    #[test]
    fn language_and_script_select_one_verified_file() {
        let root = tempfile::tempdir().unwrap();
        for (tag, name) in [("en-US", "Inter"), ("ko_KR", "Pretendard"), ("ja", "Noto Sans JP"),
            ("zh-Hans", "Noto Sans SC"), ("zh-TW", "Noto Sans TC"), ("zh-Hant-HK", "Noto Sans TC")] {
            let font = for_language(tag).unwrap();
            assert_eq!(font.name, name);
            assert!(font.verified_path(root.path()).is_none());
        }
        assert!(for_language("ar").is_none());
        let jp = for_language("ja").unwrap();
        let entry = jp.entry();
        let transport = move |url: &str| -> Result<Box<dyn super::super::transport::Body>, Error> {
            assert_eq!(url, jp.source());
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSansJP[wght].ttf");
            Ok(Box::new(std::io::Cursor::new(std::fs::read(source)?)))
        };
        let downloads = Downloads::with(root.path().join("ui-fonts"), vec![entry.clone()],
            Arc::new(transport), Options { reserve_bytes: 0, free_space: Arc::new(|_| Ok(1 << 40)) }).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        downloads.start_with(&json!({"id": entry.id, "consent": true, "catalog_version": downloads.catalog_version()}),
            move |_| tx.send(()).unwrap()).unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
        let file = downloads.destination(&entry).join(&entry.artifacts[0].filename);
        assert_eq!(jp.verified_path(root.path()).as_ref(), Some(&file));
        std::fs::write(&file, vec![0; jp.bytes as usize]).unwrap();
        assert!(jp.verified_path(root.path()).is_none());
    }
}
