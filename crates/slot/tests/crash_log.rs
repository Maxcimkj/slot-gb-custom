use std::fs;

use slot::crash::keep_last_run;

#[test]
fn a_crashed_run_keeps_its_log_and_a_clean_one_does_not() {
    let d = tempfile::tempdir().unwrap();
    let logs = d.path();
    let crash = logs.join("crash");
    let reports = || {
        let mut names: Vec<String> = fs::read_dir(&crash)
            .map(|all| {
                all.map(|e| e.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    };

    keep_last_run(logs, |_| 0);
    assert!(reports().is_empty());

    fs::write(logs.join("slot.log"), "slot: boot\n").unwrap();
    keep_last_run(logs, |_| 0);
    assert!(reports().is_empty(), "a clean run was kept as a crash");
    assert_eq!(fs::read(logs.join("slot.log.1")).unwrap(), b"slot: boot\n");

    fs::create_dir_all(&crash).unwrap();
    for day in 1..=5 {
        fs::write(
            crash.join(format!("slot-2026-01-0{day}_00-00-00.log")),
            "old",
        )
        .unwrap();
    }
    fs::write(crash.join("notes.txt"), "mine").unwrap();
    let mut crashed = b"slot: boot \xff\n".to_vec();
    crashed.extend(b"slot: crash: SIGSEGV in thread slot-emu addr 0x0 pc 0x1\n");
    fs::write(logs.join("slot.log"), &crashed).unwrap();
    keep_last_run(logs, |_| 0);

    let kept = reports();
    assert_eq!(kept.len(), 6, "{kept:?}");
    assert_eq!(kept[0], "notes.txt");
    assert_eq!(kept[1], "slot-2026-01-02_00-00-00.log");
    assert_eq!(fs::read(crash.join(&kept[5])).unwrap(), crashed);
    assert!(!logs.join("slot.log").exists());
}
