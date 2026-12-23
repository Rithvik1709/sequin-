#![forbid(unsafe_code)]

pub mod ast;
pub mod capability;
pub mod checker;
pub mod diagnostic;
pub mod diff;
pub mod format;
pub mod gateway;
pub mod helpers;
pub mod interpreter;
pub mod lexer;
pub mod library;
pub mod parser;
pub mod project;
pub mod server;
pub mod types;
pub mod value;

use diagnostic::Diagnostic;
use project::{Project, Reader};

pub const MAX_SOURCE_BYTES: usize = 512 * 1024;
const STACK_BYTES: usize = 256 * 1024 * 1024;

pub fn analyse(source: &str) -> Result<Project, Vec<Diagnostic>> {
    const ONLY: &str = "program.sqn";
    analyse_file(ONLY, &mut |path| {
        Ok((path == ONLY).then(|| source.to_owned()))
    })
}

pub fn analyse_file(path: &str, read: Reader) -> Result<Project, Vec<Diagnostic>> {
    let mut project = project::load(path, read)?;
    let (problems, _, float_sums) = checker::inspect(&project);
    project.float_sums = float_sums;
    if problems.is_empty() {
        Ok(project)
    } else {
        Err(problems)
    }
}

pub fn with_large_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, work)
            .expect("the operating system refused to start a worker thread")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
