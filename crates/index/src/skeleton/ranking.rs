//! Which declaration of a name wins, and the lookups built on that ranking: autoload checks, class
//! declarers, implementers and composers, and the files using a trait.

use super::*;

/// User code wins over vendor, which wins over stubs.
///
/// A project can legitimately declare a name that a dependency also declares — a polyfill, or a
/// forked package — and the copy the developer is editing is the one they mean.
/// Which declaration of a name wins, when several exist.
///
/// A dependency's *test data* ranks below everything, stubs included, and that is the whole reason
/// this is not a match on the origin alone. PHP_CodeSniffer ships its lint fixtures as real files
/// -- `src/Standards/Generic/Tests/PHP/ForbiddenFunctionsUnitTest.inc` declares a bare
/// `function count() {}` -- and under plain `User < Vendor < Stub` that beat the real
/// two-parameter stub. Goto on `count()` landed in a lint fixture and hover said it took no
/// arguments, in every project with PHP_CodeSniffer as a dev dependency. There are 454 such
/// declarations in the one measured here, `sizeof`, `define`, `exit` and `match` among them.
///
/// Ranked rather than skipped, deliberately: the file is still indexed and still answers when
/// nothing else declares the name, so a dependency whose only declaration of something is in a test
/// directory does not vanish. What it cannot do is shadow.
///
/// This answers for the *file*, and [`ProjectSkeleton::rank`] has one tier below every value it
/// returns -- see [`CONDITIONAL`]. Two levels rather than one argument, because only ranking has a
/// declarer to ask: [`ProjectSkeleton::implementers_of`] sorts classes, which carry no symbol index,
/// and a `false` passed there would read as a claim rather than as the absence of one.
fn precedence(origin: SourceOrigin, path: &Path) -> u8 {
    match origin {
        SourceOrigin::User => 0,
        SourceOrigin::Vendor if !is_test_data(path) => 1,
        SourceOrigin::Stub => 2,
        SourceOrigin::Vendor => 3,
    }
}

/// The tier of a declaration PHP reaches only when the code around it runs -- below all four above,
/// whatever file it is in and whoever wrote it.
///
/// `if (!function_exists('str_starts_with')) { function str_starts_with(?string $haystack, ?string
/// $needle) {} }` states its own precedence: it applies when nothing else declared the name, and
/// never otherwise. 402 names on one measured checkout are written that way and 113 of them shadow
/// a bundled stub, so ranking them by origin replaces PHP's own signatures with a polyfill's -- and
/// a polyfill widens its parameters to `?string`, which quietly closes every nullable-argument
/// finding against them.
///
/// Last and not skipped, for the reason a dependency's test data is: the declaration is still the
/// answer when nothing else declares the name, which is the whole case a polyfill exists for.
const CONDITIONAL: u8 = 4;

/// The tier of a declaration its author marked `@ignore` -- below even a conditional one.
///
/// phpDocumentor's "not part of the API", and where a name has two declarers it is the only thing in
/// the source that tells them apart. WordPress's `wp-admin/includes/noop.php` declares nineteen of
/// its commonest functions as `function __() {}` for one minimal load path, beside the real
/// `__( $text, $domain = 'default' )` in `wp-includes/l10n.php`; both are unconditional user code in
/// the same checkout, and the two files are never loaded together, which nothing states. Eighteen of
/// the nineteen carry the tag.
///
/// Believing the noop cost **18 906 of 23 092 findings** on a clean WordPress checkout -- 82 % of
/// everything the checker said, from nineteen declarations, and every one of them the shape
/// `__() takes at most 0 arguments, 1 given`.
///
/// Below `CONDITIONAL` because the claim is weaker still: a polyfill asks to be used when nothing
/// else declared the name, and this asks not to be read as the declaration at all. Last and not
/// skipped, for the same reason: with one declarer it is still the answer.
const IGNORED: u8 = 5;

/// Whether a path runs through a directory a package keeps its tests in.
///
/// A whole path component, so `src/Contest/` and `tests.php` are not caught. Only asked of a
/// dependency: a project's own tests are code the person is editing, and rank first like the rest
/// of it.
fn is_test_data(path: &Path) -> bool {
    path.components().any(|part| {
        matches!(
            part.as_os_str().to_str(),
            Some("tests" | "Tests" | "test" | "Test" | "fixtures" | "Fixtures")
        )
    })
}

impl ProjectSkeleton {
    /// Every class in the project that directly names `fqn` as a supertype or a trait, best first.
    ///
    /// A pass over the class table rather than a search of the files. The reverse of inheritance is
    /// not stored -- a class knows what it extends and nothing knows what extends it -- and storing
    /// it would be a table that grows with `vendor/`, which is the one thing this index is judged on.
    /// So it is computed, and computing it is affordable precisely because supertypes are already
    /// resolved: this compares interned names and reads no file at all.
    ///
    /// Ordered by origin and then by path, like every other list of declarers here, so two runs agree
    /// and a project's own classes come before a framework's.
    pub fn implementers_of(&self, fqn: &str) -> Vec<(FileId, &ClassSkeleton)> {
        let mut found = self
            .files
            .iter()
            .flat_map(|(file, entry)| {
                entry
                    .classes()
                    .iter()
                    .filter(|class| class.inherits_from(fqn))
                    .map(move |class| (*file, class))
            })
            .collect::<Vec<_>>();
        self.sort_classes(&mut found);
        found
    }

    /// Every class composing the trait `fqn`, best first: what [`Self::implementers_of`] answers for
    /// a trait, read off the trait map instead of a pass over every class in the project -- only a
    /// `use` can name a trait, and the map already holds every file that writes one.
    pub fn composers_of(&self, fqn: &str) -> Vec<(FileId, &ClassSkeleton)> {
        let mut found = self
            .files_using_trait(fqn)
            .iter()
            .filter_map(|file| Some((*file, self.files.get(file)?)))
            .flat_map(|(file, entry)| {
                entry
                    .classes()
                    .iter()
                    .filter(|class| class.inherits_from(fqn))
                    .map(move |class| (file, class))
            })
            .collect::<Vec<_>>();
        self.sort_classes(&mut found);
        found
    }

    /// By origin, then path, then name, like every other list of declarers here.
    fn sort_classes(&self, found: &mut [(FileId, &ClassSkeleton)]) {
        found.sort_by_cached_key(|(file, class)| {
            let entry = self.files.get(file);
            (
                entry.map_or(u8::MAX, |entry| precedence(entry.origin, &entry.path)),
                entry.map(|entry| self.display_path(entry).to_owned()),
                class.fqn().as_str().to_owned(),
            )
        });
    }

    /// The files that declare a class composing the trait `fqn`, by any spelling of its name.
    ///
    /// A superset in one direction only: two traits whose folded names collide share an entry,
    /// so a reader checks each file's classes for the trait it asked about. It never leaves a
    /// composing file out.
    pub fn files_using_trait(&self, fqn: &str) -> &[FileId] {
        self.trait_users
            .get(&Self::trait_key(fqn))
            .map_or(&[], Vec::as_slice)
    }

    /// Every entry of the trait map, for the dump that holds it to `incremental == from-scratch`:
    /// each trait by a name one of its files spells it with, and the files, in path order.
    pub(crate) fn trait_users(&self) -> Vec<(String, Vec<&FileSkeleton>)> {
        let mut entries = self
            .trait_users
            .iter()
            .filter_map(|(key, files)| {
                let files = files
                    .iter()
                    .filter_map(|file| self.files.get(file))
                    .collect::<Vec<_>>();
                let name = files
                    .iter()
                    .flat_map(|entry| entry.classes.iter())
                    .flat_map(|class| class.uses.iter())
                    .map(|used| used.fqn.as_str().to_ascii_lowercase())
                    .filter(|name| Self::trait_key(name) == *key)
                    .min()?;
                Some((name, files))
            })
            .collect::<Vec<_>>();
        for (_, files) in &mut entries {
            files.sort_by(|left, right| self.display_path(left).cmp(self.display_path(right)));
        }
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries
    }

    pub(crate) fn trait_key(fqn: &str) -> u64 {
        crate::words::WordSet::fold(fqn.trim_start_matches('\\'))
    }

    /// Every class in the project one of whose supertypes or traits `wanted` accepts.
    ///
    /// The set form of [`Self::implementers_of`], for a caller walking a hierarchy *downwards*.
    /// Taken one name at a time, a closure over a hierarchy costs one pass over the class table per
    /// class in it; this costs one per level, which for PHP is a handful whatever the project.
    ///
    /// Unordered, unlike its sibling: a walk collects across several levels and has to order the
    /// whole of what it found, so ordering each level would be work thrown away.
    pub fn implementers_matching(
        &self,
        mut wanted: impl FnMut(&str) -> bool,
    ) -> Vec<(FileId, &ClassSkeleton)> {
        let mut found = Vec::new();
        for (file, entry) in &self.files {
            for class in entry.classes() {
                if [class.extends(), class.implements(), class.uses()]
                    .into_iter()
                    .flatten()
                    .any(|named| wanted(named.fqn.as_str()))
                {
                    found.push((*file, class));
                }
            }
        }
        found
    }

    /// Every file's claim on a class-like name -- or, where no file declares it, on the class a
    /// framework's loader aliases it to.
    ///
    /// The one place a class is looked up by name, so that an alias answers wherever a declaration
    /// would. Not a fallback: the alias is as much a fact of the project as a declaration is, and a
    /// name declared and aliased at once is the declaration's, as it is in PHP, whose `class_alias`
    /// refuses a name already taken.
    pub fn class_declarers(&self, fqn: &str) -> &[Declarer] {
        let fqn = fqn.trim_start_matches('\\');
        let declared = self
            .interner
            .lookup_key(fqn)
            .map_or(&[][..], |key| self.owners.class_like(&key));
        if !declared.is_empty() || self.class_aliases.is_empty() {
            return declared;
        }
        self.class_aliases
            .get(fqn.to_ascii_lowercase().as_str())
            .and_then(|class| self.interner.lookup_key(class))
            .map_or(&[][..], |key| self.owners.class_like(&key))
    }

    /// The declarers of a name, best first.
    ///
    /// Ranking is by origin then path, never by `FileId`. A file id reflects the order files were
    /// discovered, so ranking by it would make the winner depend on discovery order — and then an
    /// index built by applying edits could disagree with one built from scratch, which is the
    /// invariant everything else is checked against.
    ///
    /// Within one tier, a class the autoloader would load from that file before one it would not:
    /// composer decides which file PHP reads for a class, and a package's IDE stub -- Eloquent Power
    /// Joins ships `.stubs.php` declaring `Illuminate\Database\Eloquent\Builder` with its own six
    /// methods -- sorts before `laravel/framework` by path and shadowed every method of the real
    /// builder: 85 accesses on Laravel.io reaching no member.
    pub fn rank(&self, declarers: &[Declarer]) -> Vec<Declarer> {
        if declarers.len() < 2 {
            return declarers.to_vec();
        }
        // Keys computed once each, as `sort_by_cached_key` would, but borrowing the path rather than
        // copying it: this runs on every lookup of a name two files declare.
        let mut keyed = Vec::with_capacity(declarers.len());
        keyed.extend(declarers.iter().map(|declarer| {
            let key = self.files.get(&declarer.file).map(|skeleton| {
                // By symbol index, which is what the declarer already is: the same identity the
                // catalog stored, so there is nothing to search and nothing to match on.
                let symbol = skeleton.scope.symbols().get(declarer.symbol as usize);
                let demoted = symbol.and_then(|symbol| match symbol {
                    _ if symbol.is_ignored() => Some(IGNORED),
                    _ if symbol.is_conditional() => Some(CONDITIONAL),
                    _ => None,
                });
                let autoloaded = symbol.is_some_and(|symbol| {
                    symbol.kind.is_class_like()
                        && self.autoloads(symbol.fqn.as_str(), &skeleton.path)
                });
                (
                    demoted.unwrap_or_else(|| precedence(skeleton.origin, &skeleton.path)),
                    !autoloaded,
                    // The path relative to the root, so ranking does not depend on where the
                    // project happens to be checked out.
                    self.display_path(skeleton),
                    declarer.symbol,
                )
            });
            (key, *declarer)
        }));
        keyed.sort_by(|left, right| left.0.cmp(&right.0));
        keyed.into_iter().map(|(_, declarer)| declarer).collect()
    }

    /// Whether composer's autoloader reads the class-like `fqn` from `path`: a PSR-4 rule maps a
    /// prefix of the name onto a directory, and the rest of the name is the file below it.
    fn autoloads(&self, fqn: &str, path: &Path) -> bool {
        // Every namespace the name lies in, from the global one down, each looked up rather than
        // every rule scanned: ranking asks this per declarer of every name with two, which is every
        // lookup of such a name, and a project has a rule per package.
        let namespaces = std::iter::once(0).chain(
            fqn.match_indices('\\')
                .map(|(at, _)| at)
                .filter(|&at| at > 0),
        );
        namespaces.into_iter().any(|end| {
            let rest = match end {
                0 => fqn,
                _ => &fqn[end + 1..],
            };
            self.rules_by_namespace
                .get(&fqn[..end])
                .is_some_and(|rules| {
                    rules
                        .iter()
                        .any(|&at| Self::is_file_for(&self.namespace_rules[at].1, rest, path))
                })
        })
    }

    /// Whether `path` is `directory`, then the segments of `rest`, then `.php` -- without building
    /// that path.
    ///
    /// Asked once per rule per declarer every time a name with two declarers is ranked, which is
    /// every lookup of such a name: building a `PathBuf` per rule was a tenth of `check` on Symfony,
    /// whose polyfills declare a few hundred names twice. The file name settles nearly every rule
    /// before anything is walked, since the class's short name has to be the file's stem.
    fn is_file_for(directory: &Path, rest: &str, path: &Path) -> bool {
        let short = rest.rsplit('\\').next().unwrap_or(rest);
        let stem = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".php"));
        if stem != Some(short) {
            return false;
        }
        let Ok(below) = path.strip_prefix(directory) else {
            return false;
        };
        let mut components = below.components();
        let mut segments = rest.split('\\').peekable();
        while let Some(segment) = segments.next() {
            let Some(std::path::Component::Normal(component)) = components.next() else {
                return false;
            };
            let matches = match segments.peek() {
                Some(_) => component == segment,
                // The file name, whose stem was compared above.
                None => true,
            };
            if !matches {
                return false;
            }
        }
        components.next().is_none()
    }
}
