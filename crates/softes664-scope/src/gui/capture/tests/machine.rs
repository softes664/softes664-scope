// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_file::capture::User;

use super::*;
use crate::gui::capture::machine::Machine as M;
use crate::gui::capture::words;

/// The network, the port, the link and the tick of each channel.
fn rows(m: &M) -> Vec<(Network, String, bool, bool)> {
    m.channels()
        .into_iter()
        .map(|c: Channel| (c.network, c.port, c.link, c.ticked))
        .collect()
}

fn row(net: Network, port: &str, link: bool, ticked: bool) -> (Network, String, bool, bool) {
    (net, port.into(), link, ticked)
}

#[test]
fn the_dialog_opens_empty() {
    let mut m = Machine::new(Ok(PathBuf::from("/out")));
    assert_eq!((m.address.as_str(), &m.phase), ("", &Phase::Idle));
    assert_eq!(m.address_error(), None, "nothing typed is no error");
    assert_eq!(m.connect(), None);
    assert!(m.end_system.is_none() && m.table.is_none() && m.address_lines.is_empty());
    for form in ["unix:///path/agent.sock", "ssh://user@host"] {
        assert!(ADDRESS_HINT.contains(form), "{ADDRESS_HINT}");
    }
}

#[test]
fn a_bad_address_blocks_connect_with_its_reason() {
    let mut m = Machine::new(Ok(PathBuf::from("/out")));
    for bad in ["bench", "http://bench", "unix://relative.sock", "ssh://-x"] {
        m.address = bad.into();
        assert!(m.address_error().is_some(), "{bad}");
        assert_eq!((m.connect(), &m.phase), (None, &Phase::Idle), "{bad}");
    }
    m.address = " ssh://user@bench:2222 ".into();
    assert_eq!(m.address_error(), None);
    assert_eq!(
        m.connect(),
        Some(Address::parse("ssh://user@bench:2222").unwrap())
    );
    assert_eq!(m.phase, Phase::Connecting);
    assert_eq!(m.connect(), None, "no second connect while connecting");
}

#[test]
fn end_systems_come_in_the_order_of_the_file_with_their_channels() {
    let m = connected();
    let es = |name: &str, channels: &[Network]| EndSystem {
        name: name.into(),
        channels: channels.to_vec(),
    };
    assert_eq!(
        m.end_systems(),
        [
            es("es-1", &[Network::A, Network::B]),
            es("es-2", &[Network::A])
        ]
    );
    assert_eq!(m.end_system, None, "two: the user chooses");
    assert_eq!(rows(&m), []);
}

#[test]
fn the_only_end_system_is_chosen() {
    let mut m = connecting();
    m.on(Report::Connected {
        ports: vec![port("eth3", "es-2", Network::A, true)],
        taken: Vec::new(),
        max_capture_mb: 2000,
        found: nothing(),
    });
    assert_eq!(m.end_system.as_deref(), Some("es-2"));
}

#[test]
fn an_end_system_comes_with_all_its_channels_and_one_stays_ticked() {
    let mut m = connected();
    m.choose_end_system("es-1");
    let both = [
        row(Network::A, "eth1", true, true),
        row(Network::B, "eth2", true, true),
    ];
    assert_eq!(rows(&m), both);
    m.toggle(Network::A);
    assert_eq!(
        rows(&m),
        [
            row(Network::A, "eth1", true, false),
            row(Network::B, "eth2", true, true)
        ]
    );
    m.toggle(Network::B);
    assert!(rows(&m)[1].3, "the last ticked one stays");
    m.toggle(Network::A);
    assert_eq!(rows(&m), both);
    // another End System comes with all its channels, too
    m.toggle(Network::A);
    m.choose_end_system("es-2");
    assert_eq!(rows(&m), [row(Network::A, "eth3", true, true)]);
    m.toggle(Network::A);
    assert!(rows(&m)[0].3, "the only one stays");
}

#[test]
fn start_carries_the_ticked_channels() {
    let mut m = ready();
    m.note = "first run".into();
    let asked = start_job(&mut m.clone());
    assert_eq!(asked.end_system, "es-1", "what is reserved");
    let start = Start {
        ports: vec!["eth1".into(), "eth2".into()],
        speed_mbps: 100,
        reservation: None,
        max_mb: None,
    };
    assert_eq!(asked.start, start);
    let mut place = place();
    let user = User {
        note: Some("first run".into()),
        ..User::default()
    };
    place.hold(Some(good_table(100).bytes()), &user);
    assert_eq!(asked.place, place, "table and note stay here");

    m.toggle(Network::A);
    assert_eq!(start_job(&mut m).start.ports, ["eth2"]);
    assert_eq!(m.phase, Phase::Starting);
    assert_eq!(m.start(), None, "no second start");
}

#[test]
fn links_are_read_again_without_a_word() {
    let mut m = ready();
    let t0 = Instant::now();
    assert_eq!(m.links_due(t0), Some(Job::Links));
    let later = t0 + Duration::from_secs(5);
    assert_eq!(m.links_due(later), None, "one at a time");
    let mut changed = ports();
    changed[0].link = false;
    m.on(Report::Links {
        ports: changed,
        taken: Vec::new(),
    });
    assert_eq!(
        rows(&m),
        [
            row(Network::A, "eth1", true, true),
            row(Network::B, "eth2", false, true)
        ]
    );
    assert!(m.address_lines.is_empty() && m.channel_lines.is_empty() && m.refusal.is_empty());
    assert!(m.can_start(), "no link does not matter");
    assert_eq!(m.links_due(t0 + Duration::from_millis(500)), None);
    assert_eq!(m.links_due(t0 + Duration::from_secs(1)), Some(Job::Links));
    // only while there are rows to refresh
    assert_eq!(connecting().links_due(t0), None);
    assert_eq!(resumed().links_due(t0), Some(Job::Links));
    let mut m = resumed();
    m.stop().unwrap();
    assert_eq!(m.links_due(t0), None);
}

#[test]
fn the_table_gives_the_speed_and_its_errors() {
    let mut m = connected();
    m.choose_end_system("es-1");
    assert_eq!((m.speed_mbps(), m.can_start()), (None, false));
    assert_eq!(m.start(), None, "none is chosen");
    for mbps in [100, 10] {
        choose_table(&mut m, "new.bin", Ok(good_table(mbps)));
        assert_eq!((m.speed_mbps(), m.can_start()), (Some(mbps), true));
        assert_eq!(start_job(&mut m.clone()).start.speed_mbps, mbps);
    }
    choose_table(&mut m, "new.bin", Err(error("why")));
    assert_eq!((m.speed_mbps(), m.can_start()), (None, false));
    assert_eq!(m.start(), None);
    // a table belongs to its End System
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    m.choose_end_system("es-1");
    assert!(m.table.is_some(), "the same one again");
    m.choose_end_system("es-2");
    assert_eq!(m.table, None);
}

#[test]
fn a_table_of_this_computer_is_read_at_once() {
    let mut m = connected();
    m.choose_end_system("es-1");
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    let t = m.table.as_ref().unwrap();
    assert_eq!(t.path, data("tx_100.table.bin"));
    assert_eq!((m.speed_mbps(), m.can_start()), (Some(100), true));

    let tmp = tempfile::tempdir().unwrap();
    let fast = tmp.path().join("fast.bin");
    fs::write(&fast, table_of(1000)).unwrap();
    for (path, why) in [
        (
            fast,
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
        (
            data("tx_100.pcap"),
            "This file is not a configuration table.",
        ),
        (tmp.path().join("none.bin"), "This file cannot be read."),
    ] {
        m.set_table(ChosenTable::here(&path));
        let lines = m.table.as_ref().unwrap().read.as_ref().unwrap_err();
        assert_eq!(lines[0], Line::error(why));
        let folder = path.parent().unwrap().display().to_string();
        assert!(lines.iter().all(|l| !l.text.contains(&folder)), "{lines:?}");
        assert!(!m.can_start());
    }
}

/// The file is read again at every Start: the capture runs at its speed of that moment, which the row of
/// the channels shows then, and those very bytes go beside the recordings.
#[test]
fn every_start_reads_the_table_again() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("t.bin");
    fs::write(&file, table_of(100)).unwrap();
    let mut m = connected();
    m.choose_end_system("es-1");
    m.set_table(ChosenTable::here(&file));
    for bytes in [table_of(100), table_of(10)] {
        fs::write(&file, &bytes).unwrap();
        let mbps = CaptureTable::decode(bytes.clone()).unwrap().speed_mbps();
        let asked = start_job(&mut m);
        assert_eq!((asked.start.speed_mbps, m.speed_mbps()), (mbps, Some(mbps)));
        let mut chosen = place();
        chosen.hold(Some(&bytes), &User::default());
        assert_eq!(asked.place, chosen);
        m.on(Report::Refused(Vec::new()));
    }
}

/// The file is gone at the Start, or no table any more: nothing is sent, and it is as if such a file had
/// been chosen. Another choice helps.
#[test]
fn a_table_that_is_gone_starts_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("t.bin");
    for (now, why) in [
        (None, "This file cannot be read."),
        (Some("no table"), "This file is not a configuration table."),
    ] {
        fs::write(&file, table_of(100)).unwrap();
        let mut m = connected();
        m.choose_end_system("es-1");
        m.set_table(ChosenTable::here(&file));
        fs::remove_file(&file).unwrap();
        if let Some(now) = now {
            fs::write(&file, now).unwrap();
        }
        assert!(m.can_start(), "nobody has looked yet");
        assert_eq!((m.start(), &m.phase), (None, &Phase::Ready));
        assert_eq!(m.table, Some(ChosenTable::here(&file)));
        let lines = m.table.as_ref().unwrap().read.as_ref().unwrap_err();
        assert_eq!(lines[0], Line::error(why));
        assert_eq!((m.can_start(), m.speed_mbps()), (false, None));
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        assert!(m.start().is_some());
    }
}

#[test]
fn whole_capture_through_the_phases() {
    let mut m = ready();
    m.start().unwrap();
    begun(&mut m);
    let phase = |ms| Phase::Running {
        elapsed: Duration::from_millis(ms),
    };
    assert_eq!(m.phase, phase(0));
    for (ms, frames) in [(1_000, 44), (65_500, 900)] {
        m.on(Report::Status(running(ms, frames, &[])));
        assert_eq!(m.phase, phase(ms), "the agent's elapsed time");
        assert_eq!((m.frames["eth1"], m.size), (Some(frames), frames * 200 / 2));
    }
    let dir = PathBuf::from("/out");
    assert_eq!(m.stop(), Some(Job::Stop));
    assert!(m.stop().is_none() && !m.can_disconnect());
    // the last status before the stop
    m.on(Report::Status(running(66_000, 901, &[])));
    assert_eq!(
        m.phase,
        Phase::Stopping {
            elapsed: Duration::from_secs(66)
        }
    );
    m.on(Report::Stopped(finished(1000, &[])));
    assert_eq!(m.frames["eth1"], Some(1000));
    let dest = dir.join(RECORDING);
    let fetching = Report::Fetching {
        size: 5000,
        files: vec![dest.clone()],
    };
    m.on(fetching);
    assert!(matches!(m.phase, Phase::Fetching { size: 5000, .. }));
    m.on(Report::Fetched {
        path: dest.clone(),
        beside: Vec::new(),
    });
    assert_eq!(m.take_opened(), Some(dest));
    assert_eq!(m.take_opened(), None, "opened once");
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.address_lines, []);
    assert!(m.target().is_some(), "connect again for the next capture");
}

#[test]
fn a_port_failure_shows_once() {
    let mut m = resumed();
    m.on(Report::Status(running(1_000, 1, &["first"])));
    m.on(Report::Status(running(2_000, 2, &["first", "second"])));
    assert_eq!(texts_of(&m.channel_lines), ["First.", "Second."]);
}

/// The file is opened as after a good stop. Under the address stand the card, its cause and the good
/// news, each in its colour, until the next Connect.
#[test]
fn a_copied_file_with_a_card_left_says_both() {
    let mut m = resumed();
    m.stop().unwrap();
    let path = PathBuf::from("/out").join(RECORDING);
    m.on(Report::Fetched {
        path: path.clone(),
        beside: vec![Line::error("A card."), Line::note("Its cause.")],
    });
    assert_eq!((m.take_opened(), &m.phase), (Some(path), &Phase::Idle));
    let lines = [
        Line::error("A card."),
        Line::note("Its cause."),
        Line::good(words::SAVED),
    ];
    assert_eq!(m.lines(Steady::now()), lines);
    m.connect().unwrap();
    assert_eq!(m.address_lines, []);
}

/// Channel A of the capture ended early, for a cause of the recorder's.
const EARLY: [&str; 2] = [
    "Channel A stopped recording early: later frames are missing.",
    "The clock of the card moved.",
];

/// What went wrong comes before the good news, until the next Connect.
#[test]
fn a_copied_file_with_a_channel_that_stopped_early_says_so() {
    let mut m = resumed();
    m.stop().unwrap();
    m.on(Report::Stopped(finished(
        7,
        &[("eth1", "the clock of the card moved")],
    )));
    assert_eq!(m.address_lines, [], "only when the copy has ended");
    let path = PathBuf::from("/out").join(RECORDING);
    m.on(Report::Fetched {
        path: path.clone(),
        beside: Vec::new(),
    });
    assert_eq!((m.take_opened(), &m.phase), (Some(path), &Phase::Idle));
    let lines = [
        Line::error(EARLY[0]),
        Line::note(EARLY[1]),
        Line::good(words::SAVED),
    ];
    assert_eq!(m.lines(Steady::now()), lines);
    m.connect().unwrap();
    assert_eq!(m.address_lines, []);
}

/// The channels in the order of the form, whatever their ports are called.
#[test]
fn every_channel_that_stopped_early_is_named() {
    let mut m = connecting();
    m.on(Report::Connected {
        ports: vec![
            port("eth1", "es-1", Network::B, true),
            port("eth2", "es-1", Network::A, true),
        ],
        taken: Vec::new(),
        max_capture_mb: 2000,
        found: Found::Ended {
            line: Line::good(words::ENDED_AWAY),
            size: 5000,
        },
    });
    m.on(Report::Stopped(finished(
        7,
        &[("dock0", "c"), ("eth1", "b"), ("eth2", "a")],
    )));
    assert_eq!(texts_of(&m.address_lines), [words::ENDED_AWAY]);
    m.on(Report::Fetched {
        path: "/out/a".into(),
        beside: Vec::new(),
    });
    let lines = told(&m);
    let early = |name| format!("{name} stopped recording early: later frames are missing.");
    let (a, b, gone) = (early("Channel A"), early("Channel B"), early("Port dock0"));
    assert_eq!(lines, [&a, "A.", &b, "B.", &gone, "C.", words::SAVED]);
}

/// A channel that failed only at the stop has all its frames: other words than for one that stopped
/// early, each with its cause, channel A first.
#[test]
fn a_channel_that_failed_only_at_the_stop_has_words_of_its_own() {
    let unknown = |name| format!("{name}: lost frames are not known.");
    let early = |name| format!("{name} stopped recording early: later frames are missing.");
    let (a, b) = ("Channel A", "Channel B");
    let failed = [("eth1", "the recorder stopped: b"), ("eth2", "no end")];
    for (at_stop, first, second) in [
        (&["eth2"][..], unknown(a), early(b)),
        (&["eth1"][..], early(a), unknown(b)),
        (&["eth1", "eth2"][..], unknown(a), unknown(b)),
    ] {
        let mut m = connecting();
        m.on(Report::Connected {
            ports: vec![
                port("eth1", "es-1", Network::B, true),
                port("eth2", "es-1", Network::A, true),
            ],
            taken: Vec::new(),
            max_capture_mb: 2000,
            found: Found::Ended {
                line: Line::good(words::ENDED_AWAY),
                size: 5000,
            },
        });
        m.on(Report::Stopped(failed_at_stop(7, &failed, at_stop)));
        m.on(Report::Fetched {
            path: "/out/a".into(),
            beside: Vec::new(),
        });
        let want = [
            Line::error(first),
            Line::note("No end."),
            Line::error(second),
            Line::note("B."),
            Line::good(words::SAVED),
        ];
        assert_eq!(m.lines(Steady::now()), want, "{at_stop:?}");
    }
}

/// A channel whose file could not be counted to its end has not failed: only its losses are not known.
#[test]
fn a_channel_that_was_not_counted_says_only_that() {
    let mut m = resumed();
    let running = Running {
        frames: [("eth1".to_owned(), None)].into(),
        ..running(66_000, 900, &[])
    };
    m.on(Report::Status(running));
    assert_eq!(fmt_frames(m.frames["eth1"]), "frames unknown");
    m.stop().unwrap();
    m.on(Report::Stopped(Box::new(Finished {
        frames: [("eth1".to_owned(), None), ("eth2".to_owned(), Some(9))].into(),
        drops: [("eth1".to_owned(), None), ("eth2".to_owned(), Some(0))].into(),
        ..Finished::default()
    })));
    m.on(Report::Fetched {
        path: "/out/a".into(),
        beside: Vec::new(),
    });
    let unknown = "Channel A: lost frames are not known.";
    let lines = [Line::error(unknown), Line::good(words::SAVED)];
    assert_eq!(m.lines(Steady::now()), lines);
}

/// A file that was not copied does not make the channel forgotten, and the next capture has none
/// of it.
#[test]
fn a_channel_that_stopped_early_is_told_without_the_file_too() {
    let mut m = resumed();
    m.stop().unwrap();
    m.on(Report::Stopped(finished(
        7,
        &[("eth1", "the clock of the card moved")],
    )));
    m.on(Report::Over);
    m.on(Report::Failed(error(words::COPY_CANCELLED)));
    let lines = [EARLY[0], EARLY[1], words::COPY_CANCELLED];
    assert_eq!(texts_of(&m.address_lines), lines);

    // the next one ended well
    m.connect().unwrap();
    answer(&mut m, found(running(1_000, 1, &[])));
    m.stop().unwrap();
    m.on(Report::Stopped(finished(7, &[])));
    m.on(Report::Fetched {
        path: "/out/a".into(),
        beside: Vec::new(),
    });
    assert_eq!(m.address_lines, []);
}

#[test]
fn a_refused_stop_goes_back_to_running_with_its_reason() {
    let why = words::not_stopped("es-1 is reserved by alice: board test");
    let refused = || Report::StopRefused(why.clone());
    let phase = |s| Phase::Running {
        elapsed: Duration::from_secs(s),
    };
    let mut m = resumed();
    m.stop().unwrap();
    m.on(Report::Status(running(66_000, 501, &[])));
    m.on(refused());
    assert_eq!(m.phase, phase(66), "the time it had");
    assert_eq!(m.refusal, why);
    assert!(m.address_lines.is_empty() && m.channel_lines.is_empty());
    assert!(m.can_disconnect());
    m.on(Report::Status(running(67_000, 502, &[])));
    assert_eq!(m.phase, phase(67));
    assert_eq!(m.refusal, why, "until the next try");

    // each way on from there clears it
    assert_eq!(m.stop(), Some(Job::Stop));
    assert_eq!(m.refusal, []);
    m.on(refused());
    assert_eq!(m.refusal, why);
    assert!(m.disconnect());
    assert_eq!(m.refusal, []);
}

/// It would stand under the Cancel of the copy.
#[test]
fn the_reason_of_a_refused_stop_goes_when_the_capture_ends() {
    let mut m = resumed();
    m.stop().unwrap();
    let why = words::not_stopped("a card");
    m.on(Report::StopRefused(why.clone()));
    assert_eq!(m.refusal, why);
    m.on(Report::Ended);
    assert_eq!(m.refusal, []);
}

#[test]
fn each_error_stands_at_its_place() {
    // a refused start keeps the session: change something and start again
    let mut m = ready();
    m.start().unwrap();
    m.on(Report::Refused(error("A capture runs.")));
    assert_eq!(m.phase, Phase::Ready);
    assert_eq!(m.refusal, error("A capture runs."));
    assert!(m.address_lines.is_empty() && m.channel_lines.is_empty());
    assert!(m.can_start());
    m.start().unwrap();
    assert_eq!(m.refusal, [], "gone with the next try");

    // a lost session: connect again
    begun(&mut m);
    m.on(Report::Failed(vec![Line::error("Lost.")]));
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.address_lines, [Line::error("Lost.")]);
    assert!(m.target().is_some());

    // the thread ended without a word
    let mut m = ready();
    m.worker_gone();
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.address_lines, [Line::error(words::CONNECTION_LOST)]);
    let mut idle = Machine::new(Ok(PathBuf::new()));
    idle.worker_gone();
    assert_eq!(idle.address_lines, []);

    // the user gave up: nothing to say
    let mut m = connecting();
    m.on(Report::Failed(Vec::new()));
    assert_eq!((m.phase, m.address_lines), (Phase::Idle, vec![]));
}

#[test]
fn without_home_start_says_so() {
    let mut m = ready();
    let mut homeless = Machine::new(client::out_dir(None));
    homeless.address = ADDRESS.into();
    homeless.connect().unwrap();
    answer(&mut homeless, nothing());
    homeless.end_system = m.end_system.take();
    homeless.table = m.table.take();
    assert_eq!(homeless.start(), None);
    let why = &homeless.refusal[0].text;
    assert!(why.contains("HOME is not set"), "{why}");
    assert_eq!(homeless.phase, Phase::Ready);
}

#[test]
fn a_new_session_keeps_what_still_holds() {
    let mut m = ready();
    let table = m.table.clone();
    m.toggle(Network::B);
    assert!(m.disconnect());
    assert_eq!((&m.phase, &m.table), (&Phase::Idle, &table));
    assert!(!m.disconnect());
    m.connect().unwrap();
    answer(&mut m, nothing());
    assert_eq!(m.end_system.as_deref(), Some("es-1"));
    assert!(!rows(&m)[1].3, "channel B stays unticked");
    assert_eq!(m.table, table);
    assert!(m.can_start(), "with the table chosen before the Connect");
    m.on(Report::Failed(error("Lost.")));
    assert_eq!((&m.phase, &m.table), (&Phase::Idle, &table));
    // another machine without that End System
    m.connect().unwrap();
    m.on(Report::Connected {
        ports: vec![
            port("eth7", "es-7", Network::A, true),
            port("eth8", "es-8", Network::A, true),
        ],
        taken: Vec::new(),
        max_capture_mb: 2000,
        found: nothing(),
    });
    assert_eq!((m.end_system, m.table), (None, None));
}

#[test]
fn display_helpers() {
    assert_eq!(fmt_elapsed(Duration::from_millis(5_900)), "0:05");
    assert_eq!(fmt_elapsed(Duration::from_secs(125)), "2:05");
    assert_eq!(fmt_elapsed(Duration::from_secs(3 * 3600 + 61)), "3:01:01");
    assert_eq!(fmt_size(512), "512 B");
    assert_eq!(fmt_size(1_500), "1.5 kB");
    assert_eq!(fmt_size(12_340_000), "12.3 MB");
    assert_eq!(fmt_size(2_000_000_000), "2.0 GB");
    assert_eq!(
        (fmt_frames(Some(1)), fmt_frames(Some(0))),
        ("1 frame".into(), "0 frames".into())
    );
    assert!((progress(0, 100) - 0.0).abs() < f32::EPSILON);
    assert!((progress(50, 100) - 0.5).abs() < f32::EPSILON);
    assert!((progress(200, 100) - 1.0).abs() < f32::EPSILON);
    assert!((progress(0, 0) - 0.0).abs() < f32::EPSILON, "not known yet");
}

// --- the user's own commands ---

/// While a command of the last capture goes on no other capture starts; a relative path has no folder to run in.
#[test]
fn a_command_at_work_or_without_its_full_path_holds_up_the_next_capture() {
    let mut m = ready();
    m.before = "~/es-1/on.sh sabre 100".into();
    m.after = "make off".into();
    assert!(m.can_start());
    m.before = "./on.sh".into();
    assert_eq!((m.can_start(), m.start()), (false, None));
    (m.before, m.after) = (" ".into(), "es-1/off".into());
    assert!(!m.can_start());
    m.after = "/es-1/off".into();
    m.work = true;
    assert!(!m.can_start());
    m.work = false;

    let asked = start_job(&mut m);
    assert_eq!(
        (asked.before, asked.after),
        (None, Some("/es-1/off".into()))
    );
    m.after.clear();
    assert!(m.at_work(), "before the answer to the Start");
    m.on(Report::Refused(Vec::new()));
    assert!(!m.at_work());
    assert!(m.disconnect() && !m.address_locked());
    m.work = true;
    assert!(m.address_locked() && m.target().is_some());
}
