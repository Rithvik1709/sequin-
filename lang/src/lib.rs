#![forbid(unsafe_code)]

pub mod ast;
pub mod capability;
pub mod checker;
pub mod diagnostic;
pub mod diff;
pub mod format;
pub mod gateway;
pub mod interpreter;
pub mod lexer;
pub mod parser;
pub mod types;
pub mod value;

use ast::Program;
use diagnostic::Diagnostic;

pub const MAX_SOURCE_BYTES: usize = 512 * 1024;
const STACK_BYTES: usize = 256 * 1024 * 1024;

pub fn analyse(source: &str) -> Result<Program, Vec<Diagnostic>> {
    let program = parser::parse(source).map_err(|error| vec![error])?;
    let problems = checker::check(&program);
    if problems.is_empty() {
        Ok(program)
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
