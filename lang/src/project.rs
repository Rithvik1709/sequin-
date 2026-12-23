use crate::ast::{Enum, Function, Import, ItemKind, Program, Record, Test};
use crate::diagnostic::{Diagnostic, Span};
use crate::parser;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

const MAX_FILES: usize = 200;
const MAX_PROJECT_BYTES: usize = 8 * 1024 * 1024;

pub type Reader<'a> = &'a mut dyn FnMut(&str) -> Result<Option<String>, String>;

pub struct File {
    pub path: String,
    pub program: Program,
    pub imports: Vec<usize>,
}

pub struct Project {
    pub files: Vec<File>,
    pub float_sums: HashSet<(usize, Span)>,
}

#[derive(Default)]
pub struct Scope<'a> {
    pub functions: HashMap<&'a str, (usize, &'a Rc<Function>)>,
    pub records: HashMap<&'a str, (usize, &'a Record)>,
    pub enums: HashMap<&'a str, (usize, &'a Enum)>,
}

impl<'a> Scope<'a> {
    fn holds(&self, name: &str) -> bool {
        self.functions.contains_key(name)
            || self.records.contains_key(name)
            || self.enums.contains_key(name)
    }

    fn add(&mut self, home: usize, kind: &'a ItemKind) {
        match kind {
            ItemKind::Function(function) if !self.holds(&function.name) => {
                self.functions.insert(&function.name, (home, function));
            }
            ItemKind::Record(record) if !self.holds(&record.name) => {
                self.records.insert(&record.name, (home, record));
            }
            ItemKind::Enum(declared) if !self.holds(&declared.name) => {
                self.enums.insert(&declared.name, (home, declared));
            }
            _ => {}
        }
    }

    pub fn names(&self) -> impl Iterator<Item = String> {
        self.functions
            .keys()
            .chain(self.records.keys())
            .chain(self.enums.keys())
            .map(|name| (*name).to_owned())
    }
}

impl Project {
    pub fn entry(&self) -> &Program {
        &self.files[0].program
    }

    pub fn functions(&self) -> impl Iterator<Item = &Rc<Function>> {
        self.entry().functions()
    }

    pub fn tests(&self) -> impl Iterator<Item = &Test> {
        self.entry().tests()
    }

    pub fn scopes(&self) -> Vec<Scope<'_>> {
        self.files
            .iter()
            .enumerate()
            .map(|(home, file)| {
                let mut scope = Scope::default();
                for (import, target) in file.program.imports().zip(&file.imports) {
                    let wanted = &self.files[*target].program;
                    for (name, _) in &import.names {
                        if let Some(kind) = wanted.shared(name) {
                            scope.add(*target, kind);
                        }
                    }
                }
                for item in &file.program.items {
                    scope.add(home, &item.kind);
                }
                scope
            })
            .collect()
    }
}

pub fn load(entry: &str, read: Reader) -> Result<Project, Vec<Diagnostic>> {
    let mut paths = vec![tidy(entry)];
    let mut origins: Vec<Option<(usize, Span)>> = vec![None];
    let mut files: Vec<File> = Vec::new();
    let mut problems = Vec::new();
    let mut size = 0;
    while files.len() < paths.len() {
        let home = files.len();
        let path = paths[home].clone();
        let source = read(&path).and_then(|source| source.ok_or_else(|| "no such file".to_owned()));
        let program = match source {
            Ok(source) => {
                size += source.len();
                parser::parse(&source).unwrap_or_else(|problem| {
                    problems.push(problem.within((home > 0).then_some(&path)));
                    Program::default()
                })
            }
            Err(reason) => {
                let (importer, span) = origins[home].unwrap_or_default();
                problems.push(
                    Diagnostic::new("I100", span, format!("cannot import `{path}`: {reason}"))
                        .fix("write the path from the folder of the file that has the import")
                        .within((importer > 0).then(|| &paths[importer])),
                );
                Program::default()
            }
        };
        let mut imports = Vec::new();
        for import in program.imports() {
            let target = match join(&path, &import.path) {
                Ok(target) => target,
                Err(problem) => {
                    problems.push(
                        Diagnostic::new("I101", import.path_span, problem)
                            .fix("write a path such as \"rules.sqn\" or \"../shared/rules.sqn\"")
                            .within((home > 0).then_some(&path)),
                    );
                    continue;
                }
            };
            imports.push(match paths.iter().position(|known| *known == target) {
                Some(index) => index,
                None => {
                    paths.push(target);
                    origins.push(Some((home, import.path_span)));
                    paths.len() - 1
                }
            });
        }
        files.push(File {
            path,
            program,
            imports,
        });
        if paths.len() > MAX_FILES || size > MAX_PROJECT_BYTES {
            problems.push(Diagnostic::new(
                "I104",
                Span::default(),
                format!("this program imports more than {MAX_FILES} files or 8 MB"),
            ));
            break;
        }
    }
    if problems.is_empty() {
        Ok(Project {
            files,
            float_sums: HashSet::new(),
        })
    } else {
        Err(problems)
    }
}

pub fn dependents(changed: &[String], importers: &[String], read: Reader) -> Vec<String> {
    let links: Vec<(&String, Vec<String>)> = importers
        .iter()
        .filter_map(|path| {
            let source = read(path).ok()??;
            let program = parser::parse(&source).ok()?;
            let targets = program
                .imports()
                .filter_map(|import: &Import| join(path, &import.path).ok())
                .collect();
            Some((path, targets))
        })
        .collect();
    let mut reached: BTreeSet<&str> = changed.iter().map(String::as_str).collect();
    loop {
        let before = reached.len();
        for (path, targets) in &links {
            if targets
                .iter()
                .any(|target| reached.contains(target.as_str()))
            {
                reached.insert(path);
            }
        }
        if reached.len() == before {
            break;
        }
    }
    reached
        .into_iter()
        .filter(|path| !changed.iter().any(|known| known == path))
        .map(str::to_owned)
        .collect()
}

pub fn remember(
    mut read: impl FnMut(&str) -> Result<Option<String>, String>,
) -> impl FnMut(&str) -> Result<Option<String>, String> {
    let mut known: HashMap<String, Result<Option<String>, String>> = HashMap::new();
    move |path| {
        if let Some(found) = known.get(path) {
            return found.clone();
        }
        let found = read(path);
        known.insert(path.to_owned(), found.clone());
        found
    }
}

pub fn tidy(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let root = if path.starts_with('/') { "/" } else { "" };
    format!("{root}{}", parts.join("/"))
}

fn join(importer: &str, target: &str) -> Result<String, String> {
    if target.starts_with('/')
        || target.contains(['\\', ':'])
        || target.chars().any(char::is_control)
    {
        return Err(format!("`{target}` is not a path inside this project"));
    }
    if !target.ends_with(".sqn") {
        return Err(format!("`{target}` must name a .sqn file"));
    }
    let folder = importer.rsplit_once('/').map_or("", |(folder, _)| folder);
    let absolute = importer.starts_with('/');
    Ok(tidy(&match (folder, absolute) {
        ("", false) => target.to_owned(),
        _ => format!("{folder}/{target}"),
    }))
}
