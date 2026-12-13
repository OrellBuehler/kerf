//! Agent evaluation suite: fixed editing tasks (`evals/`), run against the headless MCP server by
//! an agent command, and scored on the project the agent leaves behind. The scorer reads the
//! project through kerf-core's own functions; no LLM is involved in judging.

pub mod fixture;
pub mod proc;
pub mod report;
pub mod run;
pub mod score;
pub mod task;
