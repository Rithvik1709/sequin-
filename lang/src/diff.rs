use crate::analyse;
use crate::capability::{Capabilities, Capability, covered};
use crate::diagnostic::Diagnostic;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub permission: String,
    pub meaning: String,
    pub functions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    pub gained: Vec<Change>,
    pub lost: Vec<Change>,
    pub problems: Vec<String>,
}

type Declared = Vec<(String, Capabilities)>;

pub fn declared(source: &str) -> Result<Declared, Vec<Diagnostic>> {
    Ok(analyse(source)?
        .functions()
        .map(|function| (function.name.clone(), function.uses.clone()))
        .collect())
}

pub fn compare(path: &str, old: Option<&str>, new: Option<&str>) -> FileDiff {
    let mut diff = FileDiff {
        path: path.to_owned(),
        ..FileDiff::default()
    };
    let before = old
        .and_then(|source| declared(source).ok())
        .unwrap_or_default();
    let after = match new.map(declared) {
        None => Vec::new(),
        Some(Ok(after)) => after,
        Some(Err(problems)) => {
            diff.problems = problems.iter().map(ToString::to_string).collect();
            return diff;
        }
    };
    diff.gained = changes(&after, &union(&before));
    diff.lost = changes(&before, &union(&after));
    diff
}

fn union(functions: &Declared) -> Capabilities {
    functions
        .iter()
        .flat_map(|(_, uses)| uses.iter().cloned())
        .collect()
}

fn changes(functions: &Declared, known: &Capabilities) -> Vec<Change> {
    let all = union(functions);
    all.iter()
        .filter(|wanted| !covered(known, wanted))
        .filter(|wanted| {
            !all.iter()
                .any(|other| other != *wanted && other.covers(wanted))
        })
        .map(|wanted: &Capability| Change {
            permission: wanted.to_string(),
            meaning: wanted.describe(),
            functions: functions
                .iter()
                .filter(|(_, uses)| uses.contains(wanted))
                .map(|(name, _)| name.clone())
                .collect(),
        })
        .collect()
}

impl FileDiff {
    pub fn is_empty(&self) -> bool {
        self.gained.is_empty() && self.lost.is_empty() && self.problems.is_empty()
    }

    pub fn render(&self) -> String {
        let mut lines = vec![self.path.clone()];
        for problem in &self.problems {
            lines.push(format!("  cannot be checked: {problem}"));
        }
        for change in &self.gained {
            lines.push(format!(
                "  can now {} ({})",
                change.meaning,
                change.functions.join(", ")
            ));
        }
        for change in &self.lost {
            lines.push(format!("  can no longer {}", change.meaning));
        }
        lines.join("\n")
    }
}
