//! Where the test for a class would go and what it would be called.
//!
//! The place is read off the autoload rules, never guessed from a directory name: a test the
//! autoloader cannot find is one the runner does not run.

use std::path::{Path, PathBuf};

use phrost_hir::ClassKind;
use phrost_model::TextRange;

use crate::view::IndexView;

/// The base of a test where no framework names its own.
const TEST_CASE: &str = "PHPUnit\\Framework\\TestCase";

/// A test class to write.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlannedTest {
    /// The short name of the class under test.
    pub class: String,
    pub path: PathBuf,
    pub namespace: String,
    pub base: String,
    pub strict_types: bool,
    /// One per public method of the class, as the test will call them.
    pub methods: Vec<String>,
}

/// Where one test goes, before anything is asked about what is already there.
struct Place {
    namespace: String,
    directory: PathBuf,
    base: String,
}

impl IndexView<'_> {
    /// The test the class named at `at` could be given.
    pub fn planned_test(&self, at: TextRange) -> Option<PlannedTest> {
        let class = self.declared_class_at(at)?;
        if class.data.kind != ClassKind::Class || class.data.modifiers.is_abstract {
            return None;
        }
        let namespace = class.namespace().unwrap_or_default();
        if namespace.split('\\').any(|segment| segment == "Tests") {
            return None;
        }
        let path = self.current_absolute_path()?;
        if path.file_stem()?.to_str()? != class.short() {
            return None;
        }

        let place = self.test_place(&path, namespace)?;
        let name = format!("{}Test", class.short());
        let fqn = format!("{}\\{name}", place.namespace);
        let target = place.directory.join(format!("{name}.php"));
        if self.class_location(&place.base).is_none()
            || self.class_location(&fqn).is_some()
            || self.skeleton.holds_path(&target)
        {
            return None;
        }

        Some(PlannedTest {
            class: class.short().to_owned(),
            path: target,
            namespace: place.namespace,
            base: place.base,
            strict_types: class.hir.strict_types(),
            methods: class
                .public_methods()
                .map(|member| {
                    let mut name = member.name.as_str().to_owned();
                    if let Some(first) = name.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                    format!("test{name}")
                })
                .collect(),
        })
    }

    /// Through the rule the class's own namespace comes from: a framework's layout for it first,
    /// and otherwise a `Tests\` rule beside it.
    fn test_place(&self, path: &Path, namespace: &str) -> Option<Place> {
        let parent = path.parent()?;
        let rules = self.skeleton.namespace_rules();
        // The longest directory first, as composer resolves overlapping rules.
        let mut owning: Vec<_> = rules
            .iter()
            .filter_map(|(prefix, directory)| {
                let below = parent.strip_prefix(directory).ok()?;
                let below: Vec<_> = below
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                let mut declared = prefix.trim_end_matches('\\').to_owned();
                for part in &below {
                    if !declared.is_empty() {
                        declared.push('\\');
                    }
                    declared.push_str(part);
                }
                (declared == namespace).then_some((prefix, directory, below))
            })
            .collect();
        owning.sort_by_key(|(_, directory, _)| std::cmp::Reverse(directory.as_os_str().len()));

        owning.iter().find_map(|(prefix, directory, below)| {
            let mirrored = |mut namespace: String, mut into: PathBuf, base: &str| {
                for part in below {
                    namespace.push('\\');
                    namespace.push_str(part);
                    into.push(part);
                }
                Place {
                    namespace,
                    directory: into,
                    base: base.to_owned(),
                }
            };
            let framework = self.skeleton.test_layouts().iter().find_map(|layout| {
                let named = prefix.strip_prefix(&*layout.under)?.strip_suffix('\\')?;
                if named.contains('\\') || !directory.ends_with(&*layout.source_dir) {
                    return None;
                }
                let namespace = format!(
                    "{}{}\\{named}\\{}",
                    layout.under, layout.infix, layout.suite
                );
                let into = directory
                    .parent()?
                    .join(&*layout.tests_dir)
                    .join(&*layout.suite);
                Some(mirrored(namespace, into, &layout.base))
            });
            framework.or_else(|| {
                ["Tests\\Unit\\", "Tests\\"].iter().find_map(|tests| {
                    let wanted = format!("{prefix}{tests}");
                    let (_, into) = rules.iter().find(|(prefix, _)| **prefix == *wanted)?;
                    let namespace = wanted.trim_end_matches('\\').to_owned();
                    Some(mirrored(namespace, into.clone(), TEST_CASE))
                })
            })
        })
    }
}
