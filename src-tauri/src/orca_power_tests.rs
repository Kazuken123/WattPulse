use super::*;

fn rows(runtime: &str, agents: &[(&str, i64)]) -> Snapshot {
    Snapshot {
        runtime: runtime.into(),
        working: agents
            .iter()
            .map(|(id, at)| (id.to_string(), *at))
            .collect(),
    }
}

#[test]
fn overlap_survives_completion_and_late_observation_cannot_resurrect() {
    let t = Duration::ZERO;
    let wall = 2_000_000;
    let mut turns = Turns::default();
    let both = turns.observe(rows("runtime", &[("A", wall), ("B", wall)]), wall, t);
    assert_eq!(both.len(), 2);
    let b = turns.observe(rows("runtime", &[("B", wall)]), wall + 100, t);
    assert_eq!(b.len(), 1);
    let stale_a = turns.observe(
        rows("runtime", &[("A", wall + 50), ("B", wall)]),
        wall + 200,
        t,
    );
    assert_eq!(stale_a, b);
    assert!(turns
        .observe(rows("runtime", &[]), wall + 300, t)
        .is_empty());
    assert!(turns
        .observe(rows("runtime", &[("B", wall)]), wall + 400, t)
        .is_empty());
    assert_eq!(
        turns
            .observe(rows("runtime", &[("A", wall + 401)]), wall + 401, t)
            .len(),
        1
    );
}

#[test]
fn unchanged_working_expires_even_if_wall_time_freezes() {
    let t = Duration::ZERO;
    let wall = 2_000_000;
    let mut turns = Turns::default();
    assert_eq!(
        turns
            .observe(rows("runtime", &[("A", wall)]), wall, t)
            .len(),
        1
    );
    assert!(turns
        .observe(rows("runtime", &[("A", wall)]), wall, t + TURN_FRESHNESS)
        .is_empty());
    assert!(turns
        .observe(rows("runtime", &[("B", wall + 1)]), wall, t)
        .is_empty());
}

#[test]
fn backwards_wall_step_keeps_an_admitted_turn_only_until_its_awake_deadline() {
    let wall = 2_000_000;
    let mut turns = Turns::default();
    assert_eq!(
        turns.observe(rows("runtime", &[("A", wall)]), wall, Duration::ZERO),
        [TURN_FRESHNESS]
    );
    assert_eq!(
        turns.observe(
            rows("runtime", &[("A", wall)]),
            wall - 1_000,
            Duration::from_secs(1)
        ),
        [TURN_FRESHNESS]
    );
    assert!(turns
        .observe(
            rows("runtime", &[("A", wall)]),
            wall - 1_000,
            TURN_FRESHNESS
        )
        .is_empty());
}

#[test]
fn tombstone_retains_completion_fence_after_last_working_timestamp_expires() {
    let wall = 2_000_000;
    let mut turns = Turns::default();
    turns.observe(rows("runtime", &[("A", wall)]), wall + 200, Duration::ZERO);
    turns.observe(rows("runtime", &[]), wall + 100, Duration::ZERO);
    // This event was delayed before A completed, but is newer than the last observed
    // working stamp. It remains ineligible even after that older stamp has expired.
    assert!(turns
        .observe(
            rows("runtime", &[("A", wall + 150)]),
            wall + 900_050,
            TURN_FRESHNESS
        )
        .is_empty());
}

#[test]
fn an_already_aged_turn_keeps_only_its_remaining_freshness() {
    let wall = 2_000_000;
    for age_ms in (0..900_000).step_by(997) {
        let updated_at = wall - age_ms;
        let expected = TURN_FRESHNESS - Duration::from_millis(age_ms as u64);
        let mut turns = Turns::default();
        assert_eq!(
            turns.observe(rows("runtime", &[("A", updated_at)]), wall, Duration::ZERO),
            [expected]
        );
        assert!(turns
            .observe(rows("runtime", &[("A", updated_at)]), wall - 1, expected)
            .is_empty());
    }
}

#[test]
#[ignore = "requires a running local Orca native chat with an active turn and AC power"]
fn live_orca_probe_acquires_and_releases_a_real_system_request() {
    assert!(on_ac(), "the probe is restricted to AC power");
    let (app, cli) = orca_paths().expect("trusted per-user Orca installation");
    assert!(orca_instance(&app).is_some(), "Orca desktop is running");
    let (_stop, receive) = mpsc::channel();
    let snapshot = probe(&cli, &receive).expect("authenticated local working snapshot");
    assert!(
        !snapshot.working.is_empty(),
        "this test needs an active native Orca turn"
    );
    let request = Arc::new(SystemPowerRequest::default());
    let monitor = OrcaPower::start(request.clone()).expect("monitor starts");
    let deadline = Instant::now() + PROBE_TIMEOUT + Duration::from_secs(2);
    while monitor.status() == OrcaPowerStatus::Starting && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    let status = monitor.status();
    let held = request.orca_active();
    monitor.stop();
    assert_eq!(status, OrcaPowerStatus::Holding);
    assert!(held);
    assert!(!request.orca_active());
}

#[test]
fn wake_and_runtime_restart_fence_old_observations() {
    let t = Duration::ZERO;
    let wall = 2_000_000;
    let mut turns = Turns::default();
    assert_eq!(
        turns.observe(rows("before", &[("A", wall)]), wall, t).len(),
        1
    );
    turns.invalidate(wall + 100);
    assert!(turns
        .observe(rows("before", &[("A", wall)]), wall + 100, t)
        .is_empty());
    assert_eq!(
        turns
            .observe(rows("before", &[("A", wall + 101)]), wall + 101, t)
            .len(),
        1
    );
    assert!(turns
        .observe(rows("after", &[("A", wall + 101)]), wall + 200, t)
        .is_empty());
    assert_eq!(
        turns
            .observe(rows("after", &[("A", wall + 201)]), wall + 201, t)
            .len(),
        1
    );
}

#[test]
fn only_local_structured_working_rows_count() {
    let mut value = serde_json::json!({
        "ok": true,
        "_meta": {"runtimeId": "runtime"},
        "result": {"truncated": false, "hostScope": {"hostIds": ["local"]}, "agents": []}
    });
    for (id, provider, host, kind, state, main) in [
        ("A", "codex", "local", "chat", "working", "working"),
        ("B", "antigravity", "local", "chat", "working", "working"),
        ("C", "codex", "remote", "chat", "working", "working"),
        ("D", "codex", "local", "terminal", "working", "working"),
        ("E", "codex", "local", "chat", "working", "waiting"),
        ("F", "antigravity", "local", "chat", "blocked", "working"),
    ] {
        value["result"]["agents"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "orcaSessionId": id, "agent": provider, "hostId": host, "kind": kind,
                "state": state, "mainAgentState": main, "updatedAt": 2_000_000,
                "paneKey": format!("structured-agent-session-{id}:pane")
            }));
    }
    let snapshot = Snapshot::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(snapshot.working.len(), 2);
    value["result"]["truncated"] = true.into();
    assert!(Snapshot::parse(&serde_json::to_vec(&value).unwrap()).is_none());
}
