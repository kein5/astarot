//! Check the published kit's scales through its API, independent of its source layout.
use segal_cpui::{SegalRadii, SegalSpacing, SegalTypography};
use yaml_rust2::YamlLoader;

#[test]
fn design_steps_match_segal() {
    let front = include_str!("../../../DESIGN.md")
        .split("---")
        .nth(1)
        .unwrap();
    let docs = YamlLoader::load_from_str(front).unwrap();
    let design = &docs[0];

    macro_rules! check_scale {
        ($section:literal, $scale:expr, $($field:ident),+) => {{
            let scale = $scale;
            let mut expected = std::collections::BTreeMap::new();
            $(expected.insert(stringify!($field).replace('_', "-"), format!("{}px", scale.$field));)+
            if $section == "typography" {
                expected.insert("item-label".into(), expected["body"].clone());
            }
            let listed = &design[$section];
            assert_eq!(listed.as_hash().unwrap().len(), expected.len(), "{}", $section);
            for (name, size) in expected {
                let step = &listed[name.as_str()];
                let value = if $section == "typography" { &step["fontSize"] } else { step };
                assert_eq!(value.as_str(), Some(size.as_str()), "{}.{name}", $section);
            }
        }};
    }

    check_scale!(
        "typography",
        SegalTypography::default_scale(),
        description,
        readout,
        body,
        subheading,
        body_large,
        title,
        heading,
        display
    );
    check_scale!(
        "rounded",
        SegalRadii::default_scale(),
        hairline,
        small,
        control,
        dialog,
        group
    );
    check_scale!(
        "spacing",
        SegalSpacing::default_scale(),
        xsmall,
        small,
        medium,
        large,
        section
    );
}
