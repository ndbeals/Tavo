//! The G HUB guard: G HUB's agent fights over the mouse, so the daemon lets go while it runs.

/// G HUB's background agent. Its updater (`lghub_updater.exe`) alone doesn't touch the mouse.
const AGENT: &str = "lghub_agent.exe";

/// Whether G HUB's agent is among the running processes' file names.
pub fn agent_running(procs: &[String]) -> bool {
    procs.iter().any(|p| p.eq_ignore_ascii_case(AGENT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghub_guard() {
        assert!(agent_running(&["LGHUB_AGENT.EXE".into()]));
        assert!(!agent_running(&["lghub_updater.exe".into()]));
    }
}
