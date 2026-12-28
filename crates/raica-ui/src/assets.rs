use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

use crate::icon::IconName;

pub struct Assets;

fn kiki_icons() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    [
        (
            "icons/check",
            include_bytes!("../assets/icons/check.svg").as_slice(),
        ),
        (
            "icons/ring",
            include_bytes!("../assets/icons/loader-circle.svg").as_slice(),
        ),
        (
            "icons/arc",
            include_bytes!("../assets/icons/loader-circle.svg").as_slice(),
        ),
    ]
    .into_iter()
}

fn entries() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    IconName::ALL
        .iter()
        .map(|icon| (icon.path(), icon.bytes()))
        .chain(
            IconName::fill_assets()
                .iter()
                .map(|(_, path, bytes)| (*path, *bytes)),
        )
        .chain(kiki_icons())
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(entries()
            .find(|(candidate, _)| *candidate == path)
            .map(|(_, bytes)| Cow::Borrowed(bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(entries()
            .filter(|(candidate, _)| candidate.starts_with(path))
            .map(|(candidate, _)| SharedString::new_static(candidate))
            .collect())
    }
}
