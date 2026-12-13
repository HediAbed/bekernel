use std::collections::BTreeMap;
use std::fmt;

const TAG_PREFIX: char = 'v';
const VERSION_SEPARATOR: char = '.';
const TAG_REFERENCE_PREFIX: &str = "refs/tags/";
const PEELED_SUFFIX: &str = "^{}";
const LISTING_FIELD_SEPARATOR: char = '\t';

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Series {
    pub major: u32,
    pub minor: u32,
}

impl Version {
    pub fn parse(tag: &str) -> Option<Self> {
        let mut numbers = tag.strip_prefix(TAG_PREFIX)?.split(VERSION_SEPARATOR);
        let major = numbers.next()?.parse().ok()?;
        let minor = numbers.next()?.parse().ok()?;
        let patch = numbers.next().map(str::parse).transpose().ok()?;
        numbers.next().is_none().then_some(Self { major, minor, patch })
    }

    pub fn series(self) -> Series {
        Series { major: self.major, minor: self.minor }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{TAG_PREFIX}{}{VERSION_SEPARATOR}{}", self.major, self.minor)?;
        match self.patch {
            Some(patch) => write!(formatter, "{VERSION_SEPARATOR}{patch}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Series {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{VERSION_SEPARATOR}{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub commit: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub release: &'a Release,
    pub newest: bool,
    pub newest_of_series: bool,
}

pub fn parse_releases(listing: &str) -> Vec<Release> {
    let mut commits = BTreeMap::new();
    for line in listing.lines() {
        let Some((id, reference)) = line.split_once(LISTING_FIELD_SEPARATOR) else { continue };
        let Some(name) = reference.strip_prefix(TAG_REFERENCE_PREFIX) else { continue };
        let (name, peeled) = match name.strip_suffix(PEELED_SUFFIX) {
            Some(name) => (name, true),
            None => (name, false),
        };
        let Some(version) = Version::parse(name) else { continue };
        if peeled || !commits.contains_key(&version) {
            commits.insert(version, id.to_owned());
        }
    }
    commits.into_iter().map(|(version, commit)| Release { version, commit }).collect()
}

pub fn candidates(releases: &[Release], pinned: Version) -> Vec<Candidate<'_>> {
    let in_series = releases.iter().rev().find(|release| release.version.series() == pinned.series());
    let mut found: Vec<Candidate> = Vec::new();
    if let Some(release) = releases.last() {
        found.push(Candidate { release, newest: true, newest_of_series: false });
    }
    if let Some(release) = in_series {
        match found.iter_mut().find(|candidate| candidate.release.version == release.version) {
            Some(candidate) => candidate.newest_of_series = true,
            None => found.push(Candidate { release, newest: false, newest_of_series: true }),
        }
    }
    found
}

impl Candidate<'_> {
    pub fn roles(&self, pinned: Version) -> String {
        let version = self.release.version;
        let roles = [
            (self.newest, "newest release".to_owned()),
            (self.newest_of_series, format!("newest of the {} series", version.series())),
            (version == pinned, "the pinned version".to_owned()),
        ];
        let named: Vec<String> =
            roles.into_iter().filter(|(applies, _)| *applies).map(|(_, role)| role).collect();
        named.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "\
1111111111111111111111111111111111111111\trefs/tags/v2.6.39.4
2222222222222222222222222222222222222222\trefs/tags/v7.3
3333333333333333333333333333333333333333\trefs/tags/v7.3^{}
4444444444444444444444444444444444444444\trefs/tags/v7.3.4
5555555555555555555555555555555555555555\trefs/tags/v7.3.4^{}
6666666666666666666666666666666666666666\trefs/tags/v7.3.10
7777777777777777777777777777777777777777\trefs/tags/v7.3.10^{}
8888888888888888888888888888888888888888\trefs/tags/v7.4-rc1
9999999999999999999999999999999999999999\trefs/tags/v7.4
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\trefs/tags/v7.4^{}
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\trefs/tags/v2.6.11-tree
cccccccccccccccccccccccccccccccccccccccc\trefs/heads/v7.5
";

    fn version(tag: &str) -> Version {
        Version::parse(tag).unwrap()
    }

    fn release(tag: &str, commit: &str) -> Release {
        Release { version: version(tag), commit: commit.to_owned() }
    }

    #[test]
    fn reads_release_tags_and_nothing_else() {
        let tags: Vec<String> =
            parse_releases(LISTING).iter().map(|release| release.version.to_string()).collect();
        assert_eq!(tags, ["v7.3", "v7.3.4", "v7.3.10", "v7.4"]);
    }

    #[test]
    fn takes_the_commit_a_tag_peels_to_whichever_line_comes_first() {
        let releases = parse_releases(LISTING);
        assert_eq!(releases[1].commit, "5".repeat(40));
        assert_eq!(releases[3].commit, "a".repeat(40));
        let peeled_first = "3333\trefs/tags/v7.3^{}\n2222\trefs/tags/v7.3\n";
        assert_eq!(parse_releases(peeled_first), [release("v7.3", "3333")]);
        assert_eq!(parse_releases("2222\trefs/tags/v7.3\n"), [release("v7.3", "2222")]);
    }

    #[test]
    fn orders_releases_by_number_and_not_by_text() {
        assert!(version("v7.3.10") > version("v7.3.9"));
        assert!(version("v7.3.1") > version("v7.3"));
        assert!(version("v7.10") > version("v7.9.9"));
    }

    #[test]
    fn refuses_what_is_no_release_tag() {
        for tag in ["7.3.4", "v7", "v7.3.4.1", "v7.3-rc1", "v7.x", "v7.3.", ""] {
            assert_eq!(Version::parse(tag), None, "{tag}");
        }
    }

    #[test]
    fn a_version_prints_as_its_tag() {
        for tag in ["v7.3", "v7.3.4", "v6.12.80"] {
            assert_eq!(version(tag).to_string(), tag);
        }
        assert_eq!(version("v7.3.4").series().to_string(), "7.3");
    }

    #[test]
    fn tries_the_newest_release_and_the_newest_of_the_pinned_series() {
        let releases = parse_releases(LISTING);
        let found = candidates(&releases, version("v7.3.4"));
        let tags: Vec<String> = found.iter().map(|candidate| candidate.release.version.to_string()).collect();
        assert_eq!(tags, ["v7.4", "v7.3.10"]);
        assert!(found[0].newest && !found[0].newest_of_series);
        assert!(!found[1].newest && found[1].newest_of_series);
    }

    #[test]
    fn one_release_that_is_both_is_tried_once() {
        let releases = parse_releases(LISTING);
        let found = candidates(&releases, version("v7.4"));
        assert_eq!(found.len(), 1);
        assert!(found[0].newest && found[0].newest_of_series);
    }

    #[test]
    fn a_pinned_series_without_a_release_adds_no_candidate() {
        let releases = parse_releases(LISTING);
        let found = candidates(&releases, version("v6.1.1"));
        assert_eq!(found.len(), 1);
        assert!(found[0].newest);
        assert_eq!(candidates(&[], version("v7.3.4")), Vec::<Candidate>::new());
    }

    #[test]
    fn names_the_roles_of_a_candidate() {
        let releases = parse_releases(LISTING);
        let found = candidates(&releases, version("v7.4"));
        let pinned = version("v7.4");
        assert_eq!(found[0].roles(pinned), "newest release, newest of the 7.4 series, the pinned version");
        assert_eq!(found[0].roles(version("v7.3.4")), "newest release, newest of the 7.4 series");
    }
}
