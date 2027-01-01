// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ethtool exchange against a kernel played by the test, and [`Cards`] over the stand-in files.

use std::cell::RefCell;

use super::super::ports::Network;
use super::*;
use crate::remote::proto::SPEEDS;
use crate::test_data::{AUTO, fixed};

/// Modes of a card up to 1000 Mb/s: 10, 100 and 1000 full duplex with their half duplex ones, and
/// auto-negotiation.
const GIGABIT: u32 = 0x6f;

/// A fake sysfs with the cards `cards` (port and stand-in text).
struct Env {
    sys: tempfile::TempDir,
}

impl Env {
    fn new(cards: &[(&str, &str)]) -> Self {
        let env = Self {
            sys: tempfile::tempdir().unwrap(),
        };
        for (port, card) in cards {
            env.put(port, "card", card);
        }
        env
    }

    fn dir(&self, port: &str) -> PathBuf {
        self.sys.path().join("class/net").join(port)
    }

    fn put(&self, port: &str, file: &str, text: &str) {
        fs::create_dir_all(self.dir(port)).unwrap();
        fs::write(self.dir(port).join(file), format!("{text}\n")).unwrap();
    }

    fn card(&self, port: &str) -> String {
        let text = fs::read_to_string(self.dir(port).join("card")).unwrap();
        text.trim().to_owned()
    }

    /// What was asked of the port's card, in order.
    fn log(&self, port: &str) -> Vec<String> {
        let text = fs::read_to_string(self.dir(port).join("card.log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn cards(&self, names: &[&str]) -> Cards {
        Cards::read(self.sys.path(), &ports(names))
    }
}

fn ports(names: &[&str]) -> Vec<Port> {
    names
        .iter()
        .map(|name| Port {
            name: (*name).into(),
            end_system: "es".into(),
            network: Network::A,
        })
        .collect()
}

#[test]
fn every_speed_of_a_capture_has_its_link_mode_and_no_other_has() {
    for mbps in [0, 10, 100, 1000] {
        assert_eq!(mode_bit(mbps).is_some(), SPEEDS.contains(&mbps), "{mbps}");
    }
    assert!(SPEEDS.iter().all(|&mbps| mode_bit(mbps).is_some()));
    assert_eq!(speeds_text(), "10 and 100 Mb/s");
}

/// A kernel with `words` words per mask and the settings `card`; it answers as ethtool's
/// `GLINKSETTINGS` and `SLINKSETTINGS` do and keeps what was set.
struct Kernel {
    words: i8,
    card: RefCell<LinkSettings>,
    sets: RefCell<Vec<LinkSettings>>,
}

impl Kernel {
    fn new(words: i8, supported: u32, advertised: u32) -> Self {
        let mut card = LinkSettings::new(GLINKSETTINGS, words);
        card.speed = 1000;
        card.duplex = DUPLEX_FULL;
        card.autoneg = 1;
        card.eth_tp_mdix_ctrl = MDIX_AUTO;
        card.phy_address = 1;
        card.masks[0] = supported;
        card.masks[usize::from(words.unsigned_abs())] = advertised;
        Self {
            words,
            card: RefCell::new(card),
            sets: RefCell::default(),
        }
    }

    fn call(&self, s: &mut LinkSettings) -> io::Result<()> {
        let invalid = || io::Error::from_raw_os_error(libc::EINVAL);
        match s.cmd {
            GLINKSETTINGS if s.nwords != self.words => {
                *s = LinkSettings::new(GLINKSETTINGS, -self.words);
                Ok(())
            }
            GLINKSETTINGS => {
                *s = self.card.borrow().clone();
                Ok(())
            }
            SLINKSETTINGS if s.nwords == self.words && s.master_slave_cfg == 0 => {
                // as igb: a fixed speed only without a fixed MDI/MDI-X
                if s.autoneg == 0 && matches!(s.eth_tp_mdix_ctrl, MDIX_FIXED | MDIX_FIXED_X) {
                    return Err(invalid());
                }
                self.sets.borrow_mut().push(s.clone());
                Ok(())
            }
            _ => Err(invalid()),
        }
    }
}

/// The first word of the advertised link modes.
fn advertised(s: &LinkSettings) -> u32 {
    s.masks[usize::from(s.nwords.unsigned_abs())]
}

#[test]
fn the_settings_are_read_in_the_words_of_the_kernel() {
    for words in [1, 3, 127] {
        let kernel = Kernel::new(words, GIGABIT, 0x28);
        let read = get(|s| kernel.call(s)).unwrap();
        assert_eq!(read, *kernel.card.borrow(), "{words}");
        assert_eq!((read.supported(), advertised(&read)), (GIGABIT, 0x28));
    }
}

#[test]
fn an_answer_without_the_number_of_words_is_an_error() {
    for nwords in [0, 3, i8::MIN] {
        let read = get(|s| {
            s.nwords = nwords;
            Ok(())
        });
        assert!(read.is_err(), "{nwords}");
    }
}

#[test]
fn a_fixed_speed_is_asked_without_negotiation_and_keeps_the_rest() {
    let kernel = Kernel::new(3, GIGABIT, GIGABIT);
    kernel.card.borrow_mut().master_slave_cfg = 1;
    let read = get(|s| kernel.call(s)).unwrap();
    for mbps in [10, 100] {
        let fixed = read.fixed(mbps);
        put(&fixed, |s| kernel.call(s)).unwrap();
        let set = kernel.sets.borrow_mut().pop().unwrap();
        assert_eq!((set.autoneg, set.duplex, set.speed), (0, DUPLEX_FULL, mbps));
        assert_eq!((set.phy_address, set.port), (read.phy_address, read.port));
        assert_eq!(advertised(&set), advertised(&read));
    }
}

#[test]
fn a_fixed_mdi_is_given_up_with_a_fixed_speed_and_comes_back() {
    let kernel = Kernel::new(3, GIGABIT, GIGABIT);
    kernel.card.borrow_mut().eth_tp_mdix_ctrl = MDIX_FIXED_X;
    let read = get(|s| kernel.call(s)).unwrap();
    put(&read.fixed(100), |s| kernel.call(s)).unwrap();
    put(&read, |s| kernel.call(s)).unwrap();
    let sets = kernel.sets.borrow();
    assert_eq!(sets[0].eth_tp_mdix_ctrl, MDIX_AUTO);
    assert_eq!(
        (sets[1].autoneg, sets[1].eth_tp_mdix_ctrl),
        (1, MDIX_FIXED_X)
    );
    assert_eq!(advertised(&sets[1]), GIGABIT, "1000 Mb/s included");
}

#[test]
fn the_ethtool_structure_has_the_size_of_the_kernels() {
    let masks = 3 * MAX_WORDS * size_of::<u32>();
    assert_eq!(size_of::<LinkSettings>(), 48 + masks);
}

#[test]
fn only_10_and_100_are_accepted() {
    let env = Env::new(&[("pa", AUTO)]);
    let cards = env.cards(&["pa"]);
    for mbps in [10, 100] {
        assert_eq!(cards.check(&ports(&["pa"]), mbps), Ok(()));
    }
    for mbps in [0, 1, 1000, 2500] {
        let why = cards.check(&ports(&["pa"]), mbps).unwrap_err();
        assert!(why.contains("10 and 100 Mb/s"), "{why}");
    }
}

#[test]
fn a_speed_that_the_card_does_not_support_is_refused() {
    // 100 Mb/s only in half duplex
    let env = Env::new(&[
        ("pa", AUTO),
        ("pb", &AUTO.replace("supported=6f", "supported=47")),
    ]);
    let cards = env.cards(&["pa", "pb"]);
    assert_eq!(cards.check(&ports(&["pa", "pb"]), 10), Ok(()));
    let why = cards.check(&ports(&["pa", "pb"]), 100).unwrap_err();
    assert!(why.contains("pb") && why.contains("100 Mb/s"), "{why}");
}

/// The card is asked once for what it supports, however many starts there are; each start reads its
/// current setting.
#[test]
fn the_supported_speeds_are_read_once() {
    let env = Env::new(&[("pa", AUTO)]);
    let cards = env.cards(&["pa"]);
    for _ in 0..2 {
        cards.check(&ports(&["pa"]), 100).unwrap();
        drop(cards.set(&ports(&["pa"]), 100).unwrap());
    }
    let log = env.log("pa");
    let count = |what: &str| log.iter().filter(|l| *l == what).count();
    assert_eq!((count("supported"), count("current")), (1, 2), "{log:?}");
}

#[test]
fn a_card_that_was_not_read_is_refused_until_it_is_read_again() {
    let env = Env::new(&[("pa", AUTO)]);
    let cards = env.cards(&["pa", "pb"]);
    env.put("pb", "card", AUTO);
    assert_eq!(cards.check(&ports(&["pa"]), 100), Ok(()));
    let why = cards.check(&ports(&["pa", "pb"]), 100).unwrap_err();
    assert!(why.contains("port pb") && why.contains("restart"), "{why}");
    let cards = env.cards(&["pa", "pb"]);
    assert_eq!(cards.check(&ports(&["pa", "pb"]), 100), Ok(()));
}

#[test]
fn a_card_is_set_and_put_back() {
    for mbps in [10, 100] {
        let env = Env::new(&[("pa", AUTO)]);
        let cards = env.cards(&["pa"]);
        let changed = cards.set(&ports(&["pa"]), mbps).unwrap();
        assert_eq!(env.card("pa"), fixed(mbps));
        drop(changed);
        assert_eq!(
            env.card("pa"),
            AUTO,
            "auto-negotiation, 1000 Mb/s advertised"
        );
    }
}

#[test]
fn a_card_that_is_set_so_already_is_not_touched() {
    let env = Env::new(&[("pa", &fixed(100)), ("pb", AUTO)]);
    let cards = env.cards(&["pa", "pb"]);
    drop(cards.set(&ports(&["pa", "pb"]), 100).unwrap());
    // read again at the end, not set
    assert_eq!(env.log("pa"), ["supported", "current", "current"]);
    assert_eq!(env.log("pb").len(), 4, "{:?}", env.log("pb"));
    // negotiated 100 Mb/s is not the fixed setting
    let negotiated = AUTO.replace("speed=1000", "speed=100");
    env.put("pa", "card", &negotiated);
    let changed = cards.set(&ports(&["pa"]), 100).unwrap();
    assert_eq!(env.card("pa"), fixed(100));
    drop(changed);
    assert_eq!(env.card("pa"), negotiated);
}

/// Changed from outside during the capture, a card gets its setting of the start back, also one
/// that the start left as it was.
#[test]
fn put_back_gives_every_card_its_setting_of_the_start() {
    let env = Env::new(&[("pa", &fixed(100)), ("pb", AUTO)]);
    let cards = env.cards(&["pa", "pb"]);
    let changed = cards.set(&ports(&["pa", "pb"]), 100).unwrap();
    for port in ["pa", "pb"] {
        env.put(port, "card", &fixed(10));
    }
    assert_eq!(changed.put_back(), Ok(()));
    assert_eq!((env.card("pa"), env.card("pb")), (fixed(100), AUTO.into()));
    assert_eq!(
        env.log("pa").last().unwrap(),
        &format!("set {}", fixed(100))
    );
}

/// A card that cannot be put back fails [`Changed::put_back`] with its port named; the others are
/// put back all the same.
#[test]
fn a_card_that_cannot_be_put_back_is_an_error() {
    let env = Env::new(&[("pa", AUTO), ("pb", AUTO)]);
    let cards = env.cards(&["pa", "pb"]);
    let changed = cards.set(&ports(&["pa", "pb"]), 100).unwrap();
    env.put("pa", "card.error", &libc::EIO.to_string());
    let why = changed.put_back().unwrap_err();
    assert!(
        why.starts_with("port pa: its former setting is not back") && !why.contains("pb"),
        "{why}"
    );
    assert_eq!((env.card("pa"), env.card("pb")), (fixed(100), AUTO.into()));
}

/// What the agent writes for each fault is what the client reads.
#[test]
fn a_client_reads_every_card_that_was_not_put_back() {
    let env = Env::new(&[("pa", AUTO), ("pb", &fixed(100)), ("pc", &fixed(100))]);
    env.put("pc", "flags", "0x1002");
    let cards = env.cards(&["pa", "pb", "pc"]);
    let changed = cards.set(&ports(&["pa", "pb", "pc"]), 100).unwrap();
    env.put("pa", "card.error", &libc::EIO.to_string());
    fs::remove_file(env.dir("pb").join("card")).unwrap();
    env.put("pc", "flags.error", &libc::EPERM.to_string());
    let why = changed.put_back().unwrap_err();
    let left = |port: &str, fault, errno| CardLeft {
        port: port.into(),
        fault,
        error: io::Error::from_raw_os_error(errno).to_string(),
    };
    assert_eq!(
        proto::read_cards_left(&why),
        Some(vec![
            left("pa", CardFault::Restore, libc::EIO),
            left("pb", CardFault::Read, libc::ENOENT),
            left("pc", CardFault::SwitchOff, libc::EPERM),
        ]),
        "{why}"
    );
}

/// What the card and its partner report beside the setting is no change of it.
#[test]
fn the_setting_is_what_was_set() {
    let card = |text: &str| parse_card(text).unwrap();
    let start = card(&fixed(100));
    let other_support = fixed(100).replace("supported=6f", "supported=2f");
    assert!(start.same_setting(&card(&other_support)));
    for changed in [
        fixed(10),
        AUTO.into(),
        fixed(100).replace("mdix=3", "mdix=1"),
    ] {
        assert!(!start.same_setting(&card(&changed)), "{changed}");
    }
    // Two auto-negotiations that advertise other link modes are other settings.
    let auto = card(AUTO);
    assert!(auto.same_setting(&card(&AUTO.replace("supported=6f", "supported=2f"))));
    assert!(!auto.same_setting(&card(&AUTO.replace("advertised=6f", "advertised=2f"))));
}

#[test]
fn a_second_card_that_cannot_be_set_puts_the_first_back() {
    let env = Env::new(&[("pa", AUTO), ("pb", AUTO)]);
    env.put("pb", "card.error", &libc::EPERM.to_string());
    let cards = env.cards(&["pa", "pb"]);
    let why = cards.set(&ports(&["pa", "pb"]), 100).err().unwrap().why;
    assert!(
        why.contains("port pb") && why.contains("CAP_NET_ADMIN"),
        "{why}"
    );
    assert_eq!((env.card("pa"), env.card("pb")), (AUTO.into(), AUTO.into()));
    assert_eq!(env.log("pa").len(), 4, "set and put back");
}

#[test]
fn a_setting_that_cannot_be_read_changes_no_card() {
    let env = Env::new(&[("pa", AUTO), ("pb", AUTO)]);
    let cards = env.cards(&["pa", "pb"]);
    fs::remove_file(env.dir("pb").join("card")).unwrap();
    let why = cards.set(&ports(&["pa", "pb"]), 100).err().unwrap().why;
    assert!(why.contains("port pb"), "{why}");
    assert_eq!(env.log("pa"), ["supported", "current"]);
}

/// A card without a link does not tell its fixed speed, so there is nothing to put back.
#[test]
fn a_fixed_speed_that_the_card_did_not_tell_is_not_put_back() {
    let untold = AUTO.replace(
        "autoneg=1 speed=1000 duplex=1",
        "autoneg=0 speed=-1 duplex=255",
    );
    let env = Env::new(&[("pa", &untold)]);
    drop(env.cards(&["pa"]).set(&ports(&["pa"]), 100).unwrap());
    assert_eq!(env.card("pa"), fixed(100));
}

#[test]
fn only_the_up_flag_is_changed() {
    for flags in [0x1002, 0x1003, 0x1103, 0, 0xffff] {
        assert!(is_on(switched(flags, true)));
        assert!(!is_on(switched(flags, false)));
        for on in [true, false] {
            assert_eq!(switched(flags, on) & !1, flags & !1, "{flags:#x}");
        }
    }
}

/// The card that failed, and the ones before it, are as they were.
#[test]
fn a_card_that_cannot_be_switched_on_puts_all_back() {
    let env = Env::new(&[("pa", AUTO), ("pb", AUTO)]);
    for port in ["pa", "pb"] {
        env.put(port, "flags", "0x1002");
    }
    env.put("pb", "flags.error", &libc::EPERM.to_string());
    let cards = env.cards(&["pa", "pb"]);
    let why = cards.set(&ports(&["pa", "pb"]), 100).err().unwrap().why;
    assert!(
        why.contains("port pb") && why.contains("CAP_NET_ADMIN"),
        "{why}"
    );
    assert_eq!((env.card("pa"), env.card("pb")), (AUTO.into(), AUTO.into()));
    assert_eq!(env.log("pa").last().unwrap(), "off");
    assert_eq!(env.log("pb").last().unwrap(), &format!("set {AUTO}"));
}

/// A card that cannot be put back after a later one failed is named in a field of its own.
#[test]
fn a_card_not_put_back_after_a_failed_set_is_named() {
    let env = Env::new(&[("pa", AUTO), ("pb", AUTO)]);
    env.put("pb", "flags", "0x1002");
    env.put("pb", "flags.error", &libc::EPERM.to_string());
    let cards = env.cards(&["pa", "pb"]);
    // Setting pb's card writes its `card.new`: through this link it makes pa's card fail from then
    // on, after pa was set and before it is put back.
    std::os::unix::fs::symlink(
        env.dir("pa").join("card.error"),
        env.dir("pb").join("card.new"),
    )
    .unwrap();
    let failed = cards.set(&ports(&["pa", "pb"]), 100).err().unwrap();
    let left = failed.cards.unwrap();
    assert!(failed.why.starts_with("port pb") && !failed.why.contains("port pa"));
    assert!(
        left.starts_with("port pa: its former setting is not back"),
        "{left}"
    );
    assert_eq!(env.card("pa"), fixed(100));
}

/// A card that is off has no link to tell its fixed speed by; it is still switched off again.
#[test]
fn a_card_with_an_untold_speed_is_switched_off_again() {
    let untold = AUTO.replace(
        "autoneg=1 speed=1000 duplex=1",
        "autoneg=0 speed=-1 duplex=255",
    );
    let env = Env::new(&[("pa", &untold)]);
    env.put("pa", "flags", "0x1002");
    drop(env.cards(&["pa"]).set(&ports(&["pa"]), 100).unwrap());
    assert_eq!(env.log("pa").last().unwrap(), "off");
}

/// The stand-in is chosen by the sysfs root alone, and nothing else than `/sys` reaches a card.
#[test]
fn only_the_real_sysfs_stands_for_real_cards() {
    for (root, real) in [
        ("/sys", true),
        ("/sys/", true),
        ("/tmp/sys", false),
        ("", false),
    ] {
        assert_eq!(Access::new(Path::new(root)).is_real(), real, "{root:?}");
    }
    // and not even that one in a unit test
    let cards = Cards::read(Path::new("/sys"), &ports(&["lo"]));
    assert!(cards.check(&ports(&["lo"]), 100).is_err());
}
