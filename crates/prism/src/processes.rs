use std::path::PathBuf;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Default)]
pub(crate) struct JavaProcesses {
    pub game_dirs: Vec<PathBuf>,
    pub prism: bool,
    pub inaccessible: bool,
}

pub(crate) fn inspect() -> JavaProcesses {
    let Ok(mut system) = System::new() else {
        return JavaProcesses {
            inaccessible: true,
            ..JavaProcesses::default()
        };
    };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let java: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| {
            let name = process.name().to_string_lossy();
            ["java", "java.exe", "javaw.exe"]
                .iter()
                .any(|expected| name.eq_ignore_ascii_case(expected))
        })
        .map(|(pid, _)| *pid)
        .collect();
    let mut observed = JavaProcesses::default();
    observed.prism = system.processes().values().any(|p| {
        let name = p.name().to_string_lossy().to_ascii_lowercase();
        matches!(
            name.as_str(),
            "prismlauncher" | "prismlauncher.exe" | "prism launcher" | "prismlauncher.a"
        )
    });
    if java.is_empty() {
        return observed;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&java),
        true,
        ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
    );
    for pid in java {
        let Some(process) = system.process(pid) else {
            continue;
        };
        if let Some(folder) = process.cwd().and_then(|cwd| dunce::canonicalize(cwd).ok()) {
            observed.game_dirs.push(folder);
        } else {
            observed.inaccessible = true;
        }
    }
    observed
}
