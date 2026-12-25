//! Naron's version scheme (README "Version numbers"): `A.B.C+D`.
//!
//! Cargo and npm need all of `A.B.C`, so their manifests keep it (`2.3.0`, `2.4.0+1`). Everywhere
//! people see the version, a zero `C` is dropped (`2.3`, `2.4+1`), as is `+0`.

/// Compatibility of the app with its bridge (shown as `B1`). Raise it when a change
/// breaks that or adds a feature to it, together with
/// `BRIDGE_COMPAT` in `bridge/server.mjs`.
pub const BRIDGE_COMPAT: u32 = 3;
/// Compatibility between the PC and the phone bridge side (shown as `P1`). Raise it when a
/// change breaks that or adds a feature to it.
///
/// **Changing it?** Acrux (the PC app, `acrux` repo) has the same number: `PEER_COMPAT` in its
/// `src/lib.rs`. Raise both in the same piece of work. Never change one side only.
pub const PEER_COMPAT: u32 = 5;

/// The shown form of a manifest version.
pub fn display(version: &str) -> String {
    if let Some((base, pre)) = version.split_once("-pre") {
        return format!("{}-pre{pre}", display(base));
    }
    let (core, fixes) = version.split_once('+').unwrap_or((version, "0"));
    let core = match core.split('.').collect::<Vec<_>>()[..] {
        [a, b, "0"] => format!("{a}.{b}"),
        _ => core.to_owned(),
    };
    if fixes == "0" { core } else { format!("{core}+{fixes}") }
}

/// Android `versionCode`: `A*1000000 + B*10000 + C*100 + D`.
#[cfg(test)]
pub fn code(version: &str) -> u32 {
    let version = version.split_once("-pre").map_or(version, |(base, _)| base);
    let (core, fixes) = version.split_once('+').unwrap_or((version, "0"));
    let mut parts = core.split('.').chain([fixes]).map(|p| p.parse::<u32>().expect("numeric version part"));
    let mut next = || parts.next().expect("A.B.C version");
    let (a, b, c, d) = (next(), next(), next(), next());
    a * 1_000_000 + b * 10_000 + c * 100 + d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_drops_only_a_zero_third_part_and_zero_fixes() {
        for (manifest, shown) in
            [("3.0.0", "3.0"), ("2.3.0", "2.3"), ("2.4.0+1", "2.4+1"), ("2.4.1", "2.4.1"), ("2.4.1+3", "2.4.1+3"), ("2.4.1+0", "2.4.1")]
        {
            assert_eq!(display(manifest), shown);
        }
    }

    #[test]
    fn preview_shows_its_channel_and_keeps_the_base_version_code() {
        assert_eq!(display("3.3.0-pre"), "3.3-pre");
        assert_eq!(code("3.3.0-pre"), 3_030_000);
        assert_eq!(display("3.3.0-pre2"), "3.3-pre2");
        assert_eq!(code("3.3.0-pre2"), 3_030_000);
    }

    #[test]
    fn code_orders_releases() {
        assert_eq!(code("2.3.0"), 2_030_000);
        assert_eq!(code("2.4.1+3"), 2_040_103);
        assert!(code("2.4.0+9") < code("2.4.1") && code("2.4.9") < code("2.5.0"));
    }
}
