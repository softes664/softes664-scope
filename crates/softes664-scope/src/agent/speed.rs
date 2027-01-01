// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The speed of the capture ports' cards (ethtool): what each card supports, read once when the
//! agent starts, and the fixed setting of a capture, put back after it. A card that is switched off
//! (its interface is administratively down) is on for the capture only (`docs/agent-protocol.md`).
//!
//! The cards are real only under the sysfs root `/sys`. Any other root stands for cards made of
//! files ([`Access::Files`]), so a test never reaches a real one.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

mod ioctl;

use self::ioctl::ethtool;
use super::capture::NotStarted;
use super::ports::{self, DEFAULT_SYSFS, Port};
use crate::remote::proto::{self, CardFault, CardLeft, speeds_text};

/// The bit of the full duplex link mode of `mbps`; `None` for a speed no capture runs at.
fn mode_bit(mbps: u32) -> Option<u32> {
    match mbps {
        10 => Some(1),
        100 => Some(3),
        _ => None,
    }
}

/// What the cards of the configured ports support, and the way to set them.
pub struct Cards {
    access: Access,
    /// The link modes each port's card supports (the first word of its mask), or why they could not
    /// be read.
    supported: HashMap<String, Result<u32, String>>,
}

impl Cards {
    /// Reads what the cards of `ports` support, for the life of the agent. A card that cannot be
    /// read is said on stderr; [`Cards::check`] then refuses its port.
    #[must_use]
    pub fn read(sysfs: &Path, ports: &[Port]) -> Self {
        let access = Access::new(sysfs);
        let supported = ports
            .iter()
            .map(|p| {
                let modes = access.supported(&p.name).map_err(|e| e.to_string());
                if let Err(e) = &modes {
                    elog!("agent: port {}: its card cannot be read: {e}", p.name);
                }
                (p.name.clone(), modes)
            })
            .collect();
        Self { access, supported }
    }

    /// Checks that a capture on `ports` may run at `mbps`, by what [`Cards::read`] has read.
    ///
    /// # Errors
    /// A speed no capture runs at, a card that does not support it, or one that was not read.
    pub fn check(&self, ports: &[Port], mbps: u32) -> Result<(), String> {
        let Some(bit) = mode_bit(mbps) else {
            return Err(format!(
                "{mbps} Mb/s is asked for; capture supports {}",
                speeds_text()
            ));
        };
        for Port { name, .. } in ports {
            let why = match self.supported.get(name) {
                Some(Ok(modes)) if modes & (1 << bit) != 0 => continue,
                Some(Ok(_)) => {
                    return Err(format!(
                        "port {name}: its card does not support {mbps} Mb/s full duplex"
                    ));
                }
                Some(Err(why)) => why,
                None => "the port was not configured",
            };
            return Err(format!(
                "port {name}: its card could not be read when the agent started ({why}); a \
                 restart of the agent reads it again"
            ));
        }
        Ok(())
    }

    /// Sets the cards of `ports` to `mbps`, full duplex, without auto-negotiation, and switches on
    /// those that are off. A card that is set so already is not set, one that is on not switched;
    /// the setting of every card is remembered for [`Changed::put_back`].
    ///
    /// # Errors
    /// Names the port whose card cannot be read, set or switched on; what was changed before is put back
    /// then, and `cards` has those that cannot be.
    pub fn set(&self, ports: &[Port], mbps: u32) -> Result<Changed, NotStarted> {
        let mut former = Vec::with_capacity(ports.len());
        for Port { name, .. } in ports {
            let now = self
                .access
                .current(name)
                .map_err(|e| format!("port {name}: reading the setting of its card: {e}"))?;
            let flags = self
                .access
                .flags(name)
                .map_err(|e| format!("port {name}: reading whether its card is on: {e}"))?;
            former.push((name, now, is_on(flags)));
        }
        let mut changed = Changed {
            access: self.access.clone(),
            former: Vec::new(),
            switched_on: Vec::new(),
        };
        match self.change(&mut changed, former, mbps) {
            Ok(()) => Ok(changed),
            Err(why) => Err(NotStarted {
                why,
                cards: changed.put_back().err(),
                ..NotStarted::default()
            }),
        }
    }

    /// Sets each card of `former` (port, setting, switched on) to `mbps` and switches it on,
    /// keeping in `changed` what was done; stops at the first failure.
    fn change(
        &self,
        changed: &mut Changed,
        former: Vec<(&String, LinkSettings, bool)>,
        mbps: u32,
    ) -> Result<(), String> {
        for (name, now, on) in former {
            let failed = |e: &io::Error, doing: &str| format!("port {name}: {}", why(e, doing));
            let set = !now.is_fixed(mbps);
            if set {
                self.access
                    .set(name, &now.fixed(mbps))
                    .map_err(|e| failed(&e, &format!("setting its card to {mbps} Mb/s")))?;
                elog!(
                    "agent: port {name}: set to {mbps} Mb/s full duplex without auto-negotiation"
                );
            }
            changed.former.push(Former {
                name: name.clone(),
                settings: now,
                set,
            });
            if !on {
                self.access
                    .switch(name, true)
                    .map_err(|e| failed(&e, "switching its card on"))?;
                elog!("agent: port {name}: switched on");
                changed.switched_on.push(name.clone());
            }
        }
        Ok(())
    }
}

/// Why `doing` something to a card failed, for the client.
fn why(e: &io::Error, doing: &str) -> String {
    if e.raw_os_error() == Some(libc::EPERM) {
        format!("the agent has no right to set its card ({e}); it needs CAP_NET_ADMIN")
    } else {
        format!("{doing}: {e}")
    }
}

/// The card of `port` that was not put back because of `e`.
fn card_left(port: &str, fault: CardFault, e: &io::Error) -> CardLeft {
    CardLeft {
        port: port.to_owned(),
        fault,
        error: e.to_string(),
    }
}

/// The setting of a card at the start of a capture.
struct Former {
    name: String,
    settings: LinkSettings,
    /// The start set the card to another setting.
    set: bool,
}

/// The cards of a capture, with their settings at its start. [`Changed::put_back`] gives each card
/// that setting again, also one changed from outside during the capture, and switches those off
/// again that were off; dropped, it does the same and what fails is only said on stderr.
pub struct Changed {
    access: Access,
    /// Every card of the capture.
    former: Vec<Former>,
    /// The ports whose card was off.
    switched_on: Vec<String>,
}

impl Changed {
    /// Puts the cards back: a card that the start set gets its former setting; one that the start
    /// left is read and set only when its setting is another one now. A fixed setting that a card
    /// without a link did not tell cannot be put back and is only said on stderr.
    ///
    /// # Errors
    /// What failed, each naming its port; the other cards are put back all the same.
    pub fn put_back(mut self) -> Result<(), String> {
        self.restore()
    }

    /// Leaves the cards as they are: a recorder may still run on one, and the agent ends.
    pub fn leave(mut self) {
        self.former.clear();
        self.switched_on.clear();
    }

    /// The ports of the capture.
    pub fn ports(&self) -> impl Iterator<Item = &str> {
        self.former.iter().map(|f| f.name.as_str())
    }

    fn restore(&mut self) -> Result<(), String> {
        let mut failed = Vec::new();
        for Former {
            name,
            settings,
            set,
        } in std::mem::take(&mut self.former)
        {
            if let Err(e) = self.restore_one(&name, &settings, set) {
                elog!("agent: {e}");
                failed.push(e);
            }
        }
        for name in std::mem::take(&mut self.switched_on) {
            match self.access.switch(&name, false) {
                Ok(()) => elog!("agent: port {name}: switched off again"),
                Err(e) => {
                    let e = card_left(&name, CardFault::SwitchOff, &e);
                    elog!("agent: {e}");
                    failed.push(e);
                }
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(proto::cards_left(&failed))
        }
    }

    /// Gives the card of `name` its former `settings` (`set`: the start changed it).
    fn restore_one(&self, name: &str, settings: &LinkSettings, set: bool) -> Result<(), CardLeft> {
        if !set {
            let now = self
                .access
                .current(name)
                .map_err(|e| card_left(name, CardFault::Read, &e))?;
            if now.same_setting(settings) {
                return Ok(());
            }
        } else if settings.is_untold() {
            elog!(
                "agent: port {name}: its former setting is not put back: a fixed speed, which the \
                 card did not tell without a link"
            );
            return Ok(());
        }
        self.access
            .set(name, settings)
            .map_err(|e| card_left(name, CardFault::Restore, &e))?;
        elog!("agent: port {name}: its former setting is back");
        Ok(())
    }
}

impl Drop for Changed {
    fn drop(&mut self) {
        // what fails is said on stderr by `restore`
        let _ = self.restore();
    }
}

/// Commands of the ethtool ioctl: read and set the link settings.
const GLINKSETTINGS: u32 = 0x4c;
const SLINKSETTINGS: u32 = 0x4d;

const DUPLEX_FULL: u8 = 1;
const DUPLEX_UNKNOWN: u8 = 0xff;
const SPEED_UNKNOWN: u32 = u32::MAX;

/// MDI/MDI-X control: fixed to one of the two, or left to the card.
const MDIX_FIXED: u8 = 1;
const MDIX_FIXED_X: u8 = 2;
const MDIX_AUTO: u8 = 3;

/// Most words of a link mode mask (the count is a signed byte).
const MAX_WORDS: usize = 127;

/// `struct ethtool_link_settings` of `linux/ethtool.h` with room for its three masks, each of
/// `nwords` words: supported, advertised, and advertised by the partner.
#[repr(C)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkSettings {
    cmd: u32,
    speed: u32,
    duplex: u8,
    port: u8,
    phy_address: u8,
    autoneg: u8,
    mdio_support: u8,
    eth_tp_mdix: u8,
    eth_tp_mdix_ctrl: u8,
    nwords: i8,
    transceiver: u8,
    master_slave_cfg: u8,
    master_slave_state: u8,
    rate_matching: u8,
    reserved: [u32; 7],
    masks: [u32; 3 * MAX_WORDS],
}

impl LinkSettings {
    /// The request `cmd` with masks of `nwords` words, all else 0.
    fn new(cmd: u32, nwords: i8) -> Self {
        Self {
            cmd,
            speed: 0,
            duplex: 0,
            port: 0,
            phy_address: 0,
            autoneg: 0,
            mdio_support: 0,
            eth_tp_mdix: 0,
            eth_tp_mdix_ctrl: 0,
            nwords,
            transceiver: 0,
            master_slave_cfg: 0,
            master_slave_state: 0,
            rate_matching: 0,
            reserved: [0; 7],
            masks: [0; 3 * MAX_WORDS],
        }
    }

    /// The first word of the supported link modes, which holds every mode up to 1000 Mb/s.
    fn supported(&self) -> u32 {
        self.masks[0]
    }

    /// Full duplex at `mbps` without auto-negotiation.
    fn is_fixed(&self, mbps: u32) -> bool {
        self.autoneg == 0 && self.duplex == DUPLEX_FULL && self.speed == mbps
    }

    /// Whether `other` is the same setting: auto-negotiation, speed, duplex, port, MDI/MDI-X control
    /// and the advertised link modes; what the card and its partner report beside it may differ.
    fn same_setting(&self, other: &Self) -> bool {
        let key = |s: &Self| {
            let words = usize::try_from(s.nwords).unwrap_or(0).min(MAX_WORDS);
            let advertised = s.masks.get(words..2 * words).unwrap_or_default();
            let link = (s.autoneg, s.speed, s.duplex, s.port, s.eth_tp_mdix_ctrl);
            (link, advertised.to_vec())
        };
        key(self) == key(other)
    }

    /// A fixed setting that a card without a link does not tell.
    fn is_untold(&self) -> bool {
        self.autoneg == 0 && (self.speed == SPEED_UNKNOWN || self.duplex == DUPLEX_UNKNOWN)
    }

    /// These settings with a fixed `mbps` in full duplex. Cards refuse a fixed speed together with
    /// a fixed MDI or MDI-X, so that is then left to the card.
    fn fixed(&self, mbps: u32) -> Self {
        let mut fixed = self.clone();
        fixed.autoneg = 0;
        fixed.duplex = DUPLEX_FULL;
        fixed.speed = mbps;
        if matches!(fixed.eth_tp_mdix_ctrl, MDIX_FIXED | MDIX_FIXED_X) {
            fixed.eth_tp_mdix_ctrl = MDIX_AUTO;
        }
        fixed
    }
}

/// Reads the link settings through `call`, an ethtool ioctl. The first call asks how many words the
/// kernel's masks have: it answers that number, negative.
fn get(mut call: impl FnMut(&mut LinkSettings) -> io::Result<()>) -> io::Result<LinkSettings> {
    let mut ask = LinkSettings::new(GLINKSETTINGS, 0);
    call(&mut ask)?;
    let words = ask.nwords.checked_neg().filter(|n| *n > 0);
    let words = words.ok_or_else(|| io::Error::other("no size of the link modes"))?;
    let mut read = LinkSettings::new(GLINKSETTINGS, words);
    call(&mut read)?;
    if read.nwords == words {
        Ok(read)
    } else {
        Err(io::Error::other("the size of the link modes has changed"))
    }
}

/// Sets `settings`, which [`get`] has read, through `call`, an ethtool ioctl.
fn put(
    settings: &LinkSettings,
    mut call: impl FnMut(&mut LinkSettings) -> io::Result<()>,
) -> io::Result<()> {
    let mut s = settings.clone();
    s.cmd = SLINKSETTINGS;
    // the kernel refuses these two here
    s.master_slave_cfg = 0;
    s.master_slave_state = 0;
    call(&mut s)
}

/// The flag of an interface that is switched on (`IFF_UP` of `linux/if.h`).
const IFF_UP: u16 = 1;

/// Whether an interface with `flags` is switched on.
fn is_on(flags: u16) -> bool {
    flags & IFF_UP != 0
}

/// `flags` with the interface switched on or off, all else as it is.
fn switched(flags: u16, on: bool) -> u16 {
    if on { flags | IFF_UP } else { flags & !IFF_UP }
}

/// The way to the cards.
#[derive(Debug, Clone)]
enum Access {
    /// The host's cards, by ioctl.
    Real,
    /// The stand-in of the tests: in `class/net/<port>/` under this sysfs root the settings are the
    /// file `card` (see [`parse_card`]) and the interface flags the file `flags`, as in the real
    /// sysfs (without it the card is on). `card.log` gets a line per access, and the error number
    /// in `card.error` or `flags.error` makes a set or a switch fail.
    Files(PathBuf),
}

impl Access {
    /// Only [`DEFAULT_SYSFS`] stands for the host's cards.
    fn new(sysfs: &Path) -> Self {
        if sysfs == Path::new(DEFAULT_SYSFS) {
            Self::Real
        } else {
            Self::Files(sysfs.to_owned())
        }
    }

    #[cfg(test)]
    fn is_real(&self) -> bool {
        matches!(self, Self::Real)
    }

    fn port_dir(&self, port: &str) -> PathBuf {
        let sysfs = match self {
            Self::Real => Path::new(DEFAULT_SYSFS),
            Self::Files(root) => root,
        };
        ports::dir(sysfs, port)
    }

    /// The first word of the link modes the card of `port` supports.
    fn supported(&self, port: &str) -> io::Result<u32> {
        self.settings(port, "supported").map(|s| s.supported())
    }

    /// The present settings of the card of `port`.
    fn current(&self, port: &str) -> io::Result<LinkSettings> {
        self.settings(port, "current")
    }

    /// Reads the settings of the card of `port`; `what` names the reason in the stand-in's log.
    fn settings(&self, port: &str, what: &str) -> io::Result<LinkSettings> {
        match self {
            Self::Real => get(|s| ethtool(port, s)),
            Self::Files(_) => {
                let dir = self.port_dir(port);
                let text = fs::read_to_string(dir.join("card"))?;
                log(&dir, what)?;
                parse_card(&text).ok_or_else(|| io::Error::other(format!("card: {text:?}")))
            }
        }
    }

    fn set(&self, port: &str, settings: &LinkSettings) -> io::Result<()> {
        match self {
            Self::Real => put(settings, |s| ethtool(port, s)),
            Self::Files(_) => {
                let dir = self.port_dir(port);
                let card = card_text(settings);
                log(&dir, &format!("set {card}"))?;
                replace(&dir, "card", &card)
            }
        }
    }

    /// The flags of the interface `port`.
    fn flags(&self, port: &str) -> io::Result<u16> {
        match self {
            Self::Real => ioctl::flags(port),
            Self::Files(_) => {
                let text = match fs::read_to_string(self.port_dir(port).join("flags")) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(IFF_UP),
                    text => text?,
                };
                let hex = text.trim().trim_start_matches("0x");
                u16::from_str_radix(hex, 16).map_err(io::Error::other)
            }
        }
    }

    /// Switches the card of `port` on or off; its other flags stay as they are now.
    fn switch(&self, port: &str, on: bool) -> io::Result<()> {
        let flags = switched(self.flags(port)?, on);
        match self {
            Self::Real => ioctl::set_flags(port, flags),
            Self::Files(_) => {
                let dir = self.port_dir(port);
                log(&dir, if on { "on" } else { "off" })?;
                replace(&dir, "flags", &format!("{flags:#x}"))
            }
        }
    }
}

/// Gives the stand-in's file `name` in `dir` the value `text` in one step, as a test reads it
/// meanwhile; fails with the error number in `<name>.error` when there is one.
fn replace(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    if let Ok(errno) = fs::read_to_string(dir.join(format!("{name}.error"))) {
        let errno = errno.trim().parse().unwrap_or(libc::EIO);
        return Err(io::Error::from_raw_os_error(errno));
    }
    let new = dir.join(format!("{name}.new"));
    fs::write(&new, text)?;
    fs::rename(new, dir.join(name))
}

/// Adds `line` to the log of the stand-in card in `dir`.
fn log(dir: &Path, line: &str) -> io::Result<()> {
    let mut f = File::options()
        .append(true)
        .create(true)
        .open(dir.join("card.log"))?;
    writeln!(f, "{line}")
}

/// The stand-in's `card`, with the masks in hex:
/// `autoneg=1 speed=1000 duplex=1 port=0 mdix=3 advertised=6f supported=6f`.
fn card_text(s: &LinkSettings) -> String {
    let speed = s.speed.cast_signed();
    format!(
        "autoneg={} speed={speed} duplex={} port={} mdix={} advertised={:x} supported={:x}",
        s.autoneg, s.duplex, s.port, s.eth_tp_mdix_ctrl, s.masks[1], s.masks[0]
    )
}

/// Reads a [`card_text`].
fn parse_card(text: &str) -> Option<LinkSettings> {
    let value = |key: &str| {
        let mut pairs = text.split_whitespace().filter_map(|p| p.split_once('='));
        pairs.find_map(|(k, v)| (k == key).then_some(v))
    };
    let mask = |key| u32::from_str_radix(value(key)?, 16).ok();
    let mut s = LinkSettings::new(GLINKSETTINGS, 1);
    s.autoneg = value("autoneg")?.parse().ok()?;
    s.speed = value("speed")?.parse::<i32>().ok()?.cast_unsigned();
    s.duplex = value("duplex")?.parse().ok()?;
    s.port = value("port")?.parse().ok()?;
    s.eth_tp_mdix_ctrl = value("mdix")?.parse().ok()?;
    s.masks[0] = mask("supported")?;
    s.masks[1] = mask("advertised")?;
    Some(s)
}

#[cfg(test)]
mod tests;
