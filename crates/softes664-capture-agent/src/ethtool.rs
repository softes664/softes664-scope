// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The requests to the driver of the card and its answers as bytes: `SIOCETHTOOL`
//! (`linux/ethtool.h`) and the stamp filter (`linux/net_tstamp.h`) (TOR-CAPAG-011, 014, 015, 017,
//! 020, 021, 032, 034).
//!
//! Input: the answers, as the kernel wrote them over the requests. Output: the requests and what the
//! answers say; an answer that is short or of another form is an error.
//!
//! The kernel writes an answer into memory whose size it is not told; only this module makes a
//! [`Request`], with the room for the answer. The size is fixed for most. The registers and the
//! features come at most in the number asked for. The names and the statistics do so since Linux 7.0,
//! which gives none when there is another number of them by then (`ethtool_get_strings`,
//! `ethtool_get_stats`); 6.17 gives all there are, whatever was asked for. These requests therefore
//! have the room for 4096, more than any known driver has, and an answer with another number than
//! was asked for is an error.
//!
//! What is left: a driver whose number rises above 4096 after it was asked for, on such an older
//! kernel. That would write behind the request before anything here can see it.

use crate::ends::OsError;
use crate::environment::Driver;
use crate::native::{i32_at, text_at, u32_at, u64_at};

/// `ETHTOOL_GDRVINFO`.
const GET_DRIVER: u32 = 0x03;
/// `ETHTOOL_GREGS`.
const GET_REGISTERS: u32 = 0x04;
/// `ETHTOOL_GSTRINGS`.
const GET_NAMES: u32 = 0x1B;
/// `ETHTOOL_GSTATS`.
const GET_STATISTICS: u32 = 0x1D;
/// `ETHTOOL_GSSET_INFO`.
const GET_NAME_COUNT: u32 = 0x37;
/// `ETHTOOL_GFEATURES`.
const GET_FEATURES: u32 = 0x3A;
/// `ETHTOOL_SFEATURES`.
const SET_FEATURES: u32 = 0x3B;
/// `ETHTOOL_GCHANNELS`.
const GET_CHANNELS: u32 = 0x3C;
/// `ETHTOOL_SCHANNELS`.
const SET_CHANNELS: u32 = 0x3D;
/// `ETHTOOL_GET_TS_INFO`.
const GET_STAMPING: u32 = 0x41;
/// `ETHTOOL_GLINKSETTINGS`.
const GET_LINK_SETTINGS: u32 = 0x4C;

/// The size of `struct ethtool_drvinfo`.
const DRIVER_BYTES: usize = 196;
/// The place of `driver` in it.
const DRIVER_NAME_AT: usize = 4;
/// The place of `version` in it.
const DRIVER_VERSION_AT: usize = 36;
/// The place of `fw_version` in it.
const DRIVER_FIRMWARE_AT: usize = 68;
/// The size of each of these texts (`ETHTOOL_FWVERS_LEN` and its like).
const DRIVER_TEXT_BYTES: usize = 32;

/// The size of `struct ethtool_sset_info` with one count.
const NAME_COUNT_BYTES: usize = 20;
/// The place of `sset_mask` in it.
const NAME_COUNT_MASK_AT: usize = 8;
/// The place of the count in it.
const NAME_COUNT_AT: usize = 16;
/// More names than any known driver has; igb has 58 statistics with one queue, the kernel 64
/// features. A driver with more is refused, and every request for names or statistics has the room
/// for so many.
const NAMES_MAX: u32 = 4096;
/// `ETH_GSTRING_LEN`: the bytes of a name.
const NAME_BYTES: usize = 32;
/// The place of `len` in `struct ethtool_gstrings`.
const NAMES_COUNT_AT: usize = 8;
/// The place of the first name in it.
const NAMES_AT: usize = 12;

/// The place of `n_stats` in `struct ethtool_stats`.
const STATISTICS_COUNT_AT: usize = 4;
/// The place of the first value in it.
const STATISTICS_AT: usize = 8;
/// The bytes of a value.
const STATISTIC_BYTES: usize = 8;

/// The features in one block of a request.
const FEATURES_PER_BLOCK: usize = 32;
/// The place of `size` in `struct ethtool_gfeatures`.
const FEATURES_COUNT_AT: usize = 4;
/// The place of `active` of the first block in it.
const FEATURES_ACTIVE_AT: usize = 16;
/// The size of `struct ethtool_gfeatures` before its blocks.
const FEATURES_HEAD_BYTES: usize = 8;
/// The size of `struct ethtool_get_features_block`.
const FEATURE_BLOCK_BYTES: usize = 16;

/// The size of `struct ethtool_channels`.
const CHANNELS_BYTES: usize = 36;
/// The place of `rx_count` in it.
const CHANNELS_RX_AT: usize = 20;
/// The place of `other_count` in it.
const CHANNELS_OTHER_AT: usize = 28;
/// The place of `combined_count` in it.
const CHANNELS_COMBINED_AT: usize = 32;

/// The size of `struct ethtool_regs` before its words.
const REGISTERS_HEAD_BYTES: usize = 12;
/// The bytes of a word.
const REGISTER_BYTES: u32 = 4;
/// The place of `version` in it.
const REGISTERS_VERSION_AT: usize = 4;
/// The place of `len` in it.
const REGISTERS_LEN_AT: usize = 8;
/// How far the byte with the form of the dump is up in the version word.
const REGISTERS_FORM_SHIFT: u32 = 24;

/// The size of `struct ethtool_link_settings` without its masks.
const LINK_SETTINGS_BYTES: usize = 48;
/// The place of `speed` in it.
const LINK_SPEED_AT: usize = 4;
/// The place of `link_mode_masks_nwords` in it.
const LINK_MASK_WORDS_AT: usize = 15;
/// The bytes behind it for each word of a mask: three masks of 32-bit words.
const LINK_MASK_WORD_BYTES: usize = 12;
/// `SPEED_UNKNOWN`.
const SPEED_UNKNOWN: u32 = u32::MAX;
/// `SPEED_UNKNOWN` as drivers with 16 bits for the speed give it.
const SPEED_UNKNOWN_16_BITS: u32 = 0xFFFF;

/// The size of `struct ethtool_ts_info`.
const STAMPING_BYTES: usize = 44;
/// The place of `phc_index` in it.
const STAMPING_CLOCK_AT: usize = 8;

/// The size of `struct hwtstamp_config`.
const STAMP_FILTER_BYTES: usize = 12;
/// The place of `tx_type` in it.
const STAMP_TX_TYPE_AT: usize = 4;
/// The place of `rx_filter` in it.
const STAMP_RX_FILTER_AT: usize = 8;
/// `HWTSTAMP_FILTER_ALL`.
const STAMP_FILTER_ALL: i32 = 1;

/// The `ioctl` that takes a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    /// `SIOCETHTOOL`.
    Ethtool,
    /// `SIOCGHWTSTAMP`.
    StampFilterRead,
    /// `SIOCSHWTSTAMP`.
    StampFilterSet,
}

/// A request with the room for its answer, which the kernel writes over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    call: Call,
    bytes: Vec<u8>,
}

impl Request {
    /// A request of `words`, then zeros up to `size` bytes, the most the kernel reads or writes.
    fn new(call: Call, words: &[u32], size: usize) -> Request {
        let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        bytes.resize(size.max(bytes.len()), 0);
        Request { call, bytes }
    }

    /// The call that takes it.
    #[must_use]
    pub fn call(&self) -> Call {
        self.call
    }

    /// The bytes, those of the answer after the call.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes for the kernel to write to.
    #[cfg(any(test, target_os = "linux"))]
    pub(crate) fn room(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

/// An answer that is not of the form of the header.
fn wrong(what: &str, why: impl Into<String>) -> OsError {
    OsError {
        what: format!("answer of the driver: {what}"),
        why: why.into(),
    }
}

/// The error of an answer that ends before a field.
fn short(what: &'static str) -> impl Fn() -> OsError {
    move || wrong(what, "it is cut short")
}

/// Asks for the driver.
///
/// Implements: TOR-CAPAG-014
#[must_use]
pub fn driver_request() -> Request {
    Request::new(Call::Ethtool, &[GET_DRIVER], DRIVER_BYTES)
}

/// The driver, its version and the firmware of the card.
///
/// # Errors
/// The answer is cut short.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-014
pub fn driver(answer: &[u8]) -> Result<Driver, OsError> {
    let text = |at| text_at(answer, at, DRIVER_TEXT_BYTES).ok_or_else(short("driver"));
    Ok(Driver {
        name: text(DRIVER_NAME_AT)?,
        version: text(DRIVER_VERSION_AT)?,
        firmware: text(DRIVER_FIRMWARE_AT)?,
    })
}

/// A set of names a driver has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSet {
    /// The names of its statistics.
    Statistics,
    /// The names of the features of an interface.
    Features,
}

impl NameSet {
    /// Its number, `ETH_SS_STATS` or `ETH_SS_FEATURES`.
    fn number(self) -> u32 {
        match self {
            NameSet::Statistics => 1,
            NameSet::Features => 4,
        }
    }

    /// Its bit in the mask of a request for the number of names.
    fn bit(self) -> u64 {
        match self {
            NameSet::Statistics => 1 << 1,
            NameSet::Features => 1 << 4,
        }
    }
}

/// Asks for the number of the names in `set`.
///
/// Implements: TOR-CAPAG-017, TOR-CAPAG-020
#[must_use]
pub fn name_count_request(set: NameSet) -> Request {
    let mut request = Request::new(Call::Ethtool, &[GET_NAME_COUNT], NAME_COUNT_BYTES);
    if let Some(mask) = request.bytes.get_mut(NAME_COUNT_MASK_AT..NAME_COUNT_AT) {
        mask.copy_from_slice(&set.bit().to_ne_bytes());
    }
    request
}

/// The number of names in the set asked for, never 0.
///
/// # Errors
/// The driver has no such set, or the number is 0 or beyond every driver.
///
/// Implements: TOR-CAPAG-017, TOR-CAPAG-020
pub fn name_count(answer: &[u8]) -> Result<u32, OsError> {
    const WHAT: &str = "number of names";
    // The kernel clears the bit of a set the driver does not have.
    if u64_at(answer, NAME_COUNT_MASK_AT).ok_or_else(short(WHAT))? == 0 {
        return Err(wrong(WHAT, "it has no such names"));
    }
    let count = u32_at(answer, NAME_COUNT_AT).ok_or_else(short(WHAT))?;
    if (1..=NAMES_MAX).contains(&count) {
        Ok(count)
    } else {
        Err(wrong(WHAT, format!("{count} names")))
    }
}

/// `count` as a size in memory; the numbers here are far below 2^32.
fn size(count: u32) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}

/// Asks for the `count` names in `set`, `count` as [`name_count`] gave it.
///
/// It has the room for 4096 names. One for 0 would get all there are: it asks for one then,
/// and one for more than there can be asks for the most.
///
/// Implements: TOR-CAPAG-017, TOR-CAPAG-020
#[must_use]
pub fn names_request(set: NameSet, count: u32) -> Request {
    let count = count.clamp(1, NAMES_MAX);
    let room = size(NAMES_MAX).saturating_mul(NAME_BYTES);
    Request::new(
        Call::Ethtool,
        &[GET_NAMES, set.number(), count],
        NAMES_AT.saturating_add(room),
    )
}

/// The `count` names asked for.
///
/// # Errors
/// The answer has another number of names: none, or on an older kernel all, when it has changed.
///
/// Implements: TOR-CAPAG-017, TOR-CAPAG-020, TOR-CAPAG-021
pub fn names(answer: &[u8], count: u32) -> Result<Vec<String>, OsError> {
    const WHAT: &str = "names";
    let given = u32_at(answer, NAMES_COUNT_AT).ok_or_else(short(WHAT))?;
    if given != count {
        return Err(wrong(WHAT, format!("{given} names instead of {count}")));
    }
    let fields = answer.get(NAMES_AT..).ok_or_else(short(WHAT))?;
    let names: Vec<String> = fields
        .as_chunks::<NAME_BYTES>()
        .0
        .iter()
        .take(size(count))
        .filter_map(|field| text_at(field, 0, NAME_BYTES))
        .collect();
    if names.len() == size(count) {
        Ok(names)
    } else {
        Err(short(WHAT)())
    }
}

/// The place of `name` among `names`, where it has to be once.
fn place(names: &[String], name: &str) -> Result<usize, OsError> {
    let mut places = names.iter().enumerate().filter(|(_, other)| *other == name);
    match (places.next(), places.next()) {
        (Some((place, _)), None) => Ok(place),
        (None, _) => Err(wrong("names", format!("there is no {name}"))),
        (Some(_), Some(_)) => Err(wrong("names", format!("{name} is there twice"))),
    }
}

/// The names a driver gives the counters among its statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CounterNames {
    /// That of the frames the card had no buffer for.
    pub missed: &'static str,
    /// That of the damaged frames.
    pub errors: &'static str,
    /// That of the restarts of the port at a transmit timeout.
    pub tx_timeouts: &'static str,
}

/// The counters of the card among the statistics of its driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counters {
    /// `rx_missed_errors`.
    pub missed: u64,
    /// `rx_errors`.
    pub errors: u64,
    /// `tx_timeout_count`.
    pub tx_timeouts: u64,
}

/// Where the counters lie among the statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statistics {
    /// The number of all, from 1 to [`NAMES_MAX`].
    count: u32,
    missed: usize,
    errors: usize,
    tx_timeouts: usize,
}

impl Statistics {
    /// Finds the counters `wanted` by the names of the statistics.
    ///
    /// # Errors
    /// One is missing or there twice.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-032
    pub fn of(names: &[String], wanted: &CounterNames) -> Result<Statistics, OsError> {
        let missed = place(names, wanted.missed)?;
        let errors = place(names, wanted.errors)?;
        let tx_timeouts = place(names, wanted.tx_timeouts)?;
        let count = u32::try_from(names.len())
            .ok()
            .filter(|&count| count <= NAMES_MAX);
        Ok(Statistics {
            count: count.ok_or_else(|| wrong("names", "too many"))?,
            missed,
            errors,
            tx_timeouts,
        })
    }

    /// Asks for the values, naming how many there were when the names were read, with the room for
    /// 4096.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021
    #[must_use]
    pub fn request(&self) -> Request {
        let room = size(NAMES_MAX).saturating_mul(STATISTIC_BYTES);
        Request::new(
            Call::Ethtool,
            &[GET_STATISTICS, self.count],
            STATISTICS_AT.saturating_add(room),
        )
    }

    /// The counters in an answer.
    ///
    /// # Errors
    /// The answer has another number of values: they are not those of the names any more.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-032
    pub fn read(&self, answer: &[u8]) -> Result<Counters, OsError> {
        const WHAT: &str = "statistics";
        let given = u32_at(answer, STATISTICS_COUNT_AT).ok_or_else(short(WHAT))?;
        if given != self.count {
            let why = format!("{given} values instead of {}", self.count);
            return Err(wrong(WHAT, why));
        }
        let value = |place: usize| {
            let at = place
                .checked_mul(STATISTIC_BYTES)
                .and_then(|bytes| bytes.checked_add(STATISTICS_AT));
            at.and_then(|at| u64_at(answer, at)).ok_or_else(short(WHAT))
        };
        Ok(Counters {
            missed: value(self.missed)?,
            errors: value(self.errors)?,
            tx_timeouts: value(self.tx_timeouts)?,
        })
    }
}

/// The features of an interface: which bit is which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Features {
    names: Vec<String>,
}

impl Features {
    /// The features with these names, in the order of their bits.
    #[must_use]
    pub fn of(names: Vec<String>) -> Features {
        Features { names }
    }

    /// The number of blocks that hold them all.
    fn blocks(&self) -> usize {
        self.names.len().div_ceil(FEATURES_PER_BLOCK)
    }

    /// The head of a request for `blocks` blocks.
    fn head(command: u32, blocks: usize) -> [u32; 2] {
        // Room for more blocks than the head names does no harm.
        [command, u32::try_from(blocks).unwrap_or(0)]
    }

    /// Asks which features are on.
    ///
    /// Implements: TOR-CAPAG-017
    #[must_use]
    pub fn request(&self) -> Request {
        let blocks = self.blocks();
        let room = blocks.saturating_mul(FEATURE_BLOCK_BYTES);
        Request::new(
            Call::Ethtool,
            &Features::head(GET_FEATURES, blocks),
            room.saturating_add(FEATURES_HEAD_BYTES),
        )
    }

    /// The block of `name` and its bit there.
    fn bit(&self, name: &str) -> Result<(usize, u32), OsError> {
        let place = place(&self.names, name)?;
        let bit = u32::try_from(place % FEATURES_PER_BLOCK)
            .ok()
            .and_then(|bit| 1_u32.checked_shl(bit));
        let bit = bit.ok_or_else(|| wrong("features", format!("no bit for {name}")))?;
        Ok((place / FEATURES_PER_BLOCK, bit))
    }

    /// Whether the feature `name` is off in an answer.
    ///
    /// # Errors
    /// There is no such feature, or the answer has another number of blocks.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn is_off(&self, answer: &[u8], name: &str) -> Result<bool, OsError> {
        const WHAT: &str = "features";
        let (block, bit) = self.bit(name)?;
        let given = u32_at(answer, FEATURES_COUNT_AT).ok_or_else(short(WHAT))?;
        if usize::try_from(given).ok() != Some(self.blocks()) {
            let why = format!("{given} blocks instead of {}", self.blocks());
            return Err(wrong(WHAT, why));
        }
        let at = block
            .checked_mul(FEATURE_BLOCK_BYTES)
            .and_then(|bytes| bytes.checked_add(FEATURES_ACTIVE_AT));
        let active = at.and_then(|at| u32_at(answer, at));
        Ok(active.ok_or_else(short(WHAT))? & bit == 0)
    }

    /// Asks to switch the feature `name` off and to leave every other as it is.
    ///
    /// # Errors
    /// There is no such feature.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn off_request(&self, name: &str) -> Result<Request, OsError> {
        let (block, bit) = self.bit(name)?;
        let blocks = self.blocks();
        let mut words = Features::head(SET_FEATURES, blocks).to_vec();
        // `valid` names the features to change, `requested` those to switch on: none.
        words.extend((0..blocks).flat_map(|other| [if other == block { bit } else { 0 }, 0]));
        Ok(Request::new(Call::Ethtool, &words, 0))
    }
}

/// The channels of an interface, each with a queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channels {
    /// Those that only receive.
    receive: u32,
    /// Those that serve other interrupts.
    other: u32,
    /// Those that receive and send.
    combined: u32,
}

/// The numbers of channels to ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelCounts {
    /// Those that only receive.
    pub receive: u32,
    /// Those that only send.
    pub send: u32,
    /// Those that receive and send.
    pub combined: u32,
}

/// Asks for the channels.
///
/// Implements: TOR-CAPAG-017
#[must_use]
pub fn channels_request() -> Request {
    Request::new(Call::Ethtool, &[GET_CHANNELS], CHANNELS_BYTES)
}

impl Channels {
    /// The channels in an answer.
    ///
    /// # Errors
    /// The answer is cut short.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn read(answer: &[u8]) -> Result<Channels, OsError> {
        let count = |at| u32_at(answer, at).ok_or_else(short("channels"));
        Ok(Channels {
            receive: count(CHANNELS_RX_AT)?,
            other: count(CHANNELS_OTHER_AT)?,
            combined: count(CHANNELS_COMBINED_AT)?,
        })
    }

    /// Whether one queue alone receives.
    ///
    /// Implements: TOR-CAPAG-017
    #[must_use]
    pub fn is_one_queue(&self) -> bool {
        self.receive.checked_add(self.combined) == Some(1)
    }

    /// Asks for the channels `wanted`, those that serve other interrupts as they are.
    ///
    /// Implements: TOR-CAPAG-017
    #[must_use]
    pub fn change_request(&self, wanted: ChannelCounts) -> Request {
        let (rx, tx) = (wanted.receive, wanted.send);
        // cmd, the four largest numbers, which the kernel does not read, rx, tx, other, combined.
        let words = [
            SET_CHANNELS,
            0,
            0,
            0,
            0,
            rx,
            tx,
            self.other,
            wanted.combined,
        ];
        Request::new(Call::Ethtool, &words, CHANNELS_BYTES)
    }
}

/// Where the register dump of a driver has the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterDump {
    /// The form of the dump: the top byte of its version word.
    pub form: u32,
    /// The 32-bit word of RFC, counted from 0.
    pub rfc_word: u32,
    /// The 32-bit word of RJC.
    pub rjc_word: u32,
}

impl RegisterDump {
    /// The bytes of the dump up to the last of the counters.
    fn bytes(self) -> u32 {
        let words = self.rfc_word.max(self.rjc_word).saturating_add(1);
        words.saturating_mul(REGISTER_BYTES)
    }

    /// The counter in `word` of a dump in `answer`.
    fn counter(answer: &[u8], word: u32) -> Option<u32> {
        let at = size(word.saturating_mul(REGISTER_BYTES)).saturating_add(REGISTERS_HEAD_BYTES);
        u32_at(answer, at)
    }
}

/// The counters of the card that only its registers give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registers {
    /// RFC, the fragments received.
    pub rfc: u32,
    /// RJC, the jabbers received.
    pub rjc: u32,
}

/// Asks for the registers as `dump` has them, up to the last of the counters.
///
/// Implements: TOR-CAPAG-020
#[must_use]
pub fn registers_request(dump: RegisterDump) -> Request {
    Request::new(
        Call::Ethtool,
        &[GET_REGISTERS, 0, dump.bytes()],
        size(dump.bytes()).saturating_add(REGISTERS_HEAD_BYTES),
    )
}

/// The two counters in an answer, which has to be as `dump` says.
///
/// # Errors
/// The dump is of another form or ends before the last of the counters.
///
/// Implements: TOR-CAPAG-020, TOR-CAPAG-021
pub fn registers(answer: &[u8], dump: RegisterDump) -> Result<Registers, OsError> {
    const WHAT: &str = "registers";
    let version = u32_at(answer, REGISTERS_VERSION_AT).ok_or_else(short(WHAT))?;
    if version >> REGISTERS_FORM_SHIFT != dump.form {
        return Err(wrong(
            WHAT,
            format!("a dump of the version {version:#010x}"),
        ));
    }
    let given = u32_at(answer, REGISTERS_LEN_AT).ok_or_else(short(WHAT))?;
    if given < dump.bytes() {
        return Err(wrong(WHAT, format!("a dump of {given} bytes")));
    }
    let counter = |word| RegisterDump::counter(answer, word).ok_or_else(short(WHAT));
    Ok(Registers {
        rfc: counter(dump.rfc_word)?,
        rjc: counter(dump.rjc_word)?,
    })
}

/// The number of 32-bit words in each mask of link modes, which the kernel tells; 0 to 127.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaskWords(u8);

impl MaskWords {
    /// The number is not known yet.
    pub const NONE: MaskWords = MaskWords(0);
}

/// An answer to a request for the link settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSettings {
    /// The masks have this number of words: it has to be asked again with it.
    MaskWords(MaskWords),
    /// The link speed in Mbit/s, `None` when it is unknown.
    Speed(Option<u32>),
}

/// Asks for the link settings with masks of `words` words.
///
/// Implements: TOR-CAPAG-034
#[must_use]
pub fn link_settings_request(words: MaskWords) -> Request {
    let masks = usize::from(words.0).saturating_mul(LINK_MASK_WORD_BYTES);
    let mut request = Request::new(
        Call::Ethtool,
        &[GET_LINK_SETTINGS],
        LINK_SETTINGS_BYTES.saturating_add(masks),
    );
    if let Some(field) = request.bytes.get_mut(LINK_MASK_WORDS_AT) {
        *field = words.0;
    }
    request
}

/// The answer to a request with masks of `asked` words. A speed of 0 or of all bits is unknown, as
/// ethtool(8) prints it.
///
/// # Errors
/// The number of mask words is neither the one asked for nor the one to ask for.
///
/// Implements: TOR-CAPAG-034
pub fn link_settings(answer: &[u8], asked: MaskWords) -> Result<LinkSettings, OsError> {
    const WHAT: &str = "link settings";
    let field = answer.get(LINK_MASK_WORDS_AT).ok_or_else(short(WHAT))?;
    let given = i8::from_ne_bytes([*field]);
    // The number to ask for comes negative.
    if let Some(words) = given
        .checked_neg()
        .and_then(|words| u8::try_from(words).ok())
        && words != 0
    {
        return Ok(LinkSettings::MaskWords(MaskWords(words)));
    }
    if asked == MaskWords::NONE || *field != asked.0 {
        return Err(wrong(WHAT, format!("masks of {given} words")));
    }
    let speed = u32_at(answer, LINK_SPEED_AT).ok_or_else(short(WHAT))?;
    let known = !matches!(speed, 0 | SPEED_UNKNOWN_16_BITS | SPEED_UNKNOWN);
    Ok(LinkSettings::Speed(known.then_some(speed)))
}

/// Asks what stamps the card has.
///
/// Implements: TOR-CAPAG-032
#[must_use]
pub fn stamping_request() -> Request {
    Request::new(Call::Ethtool, &[GET_STAMPING], STAMPING_BYTES)
}

/// The number of the clock of the card, `N` of `/dev/ptpN`.
///
/// # Errors
/// The card has no clock.
///
/// Implements: TOR-CAPAG-032
pub fn clock_index(answer: &[u8]) -> Result<u32, OsError> {
    const WHAT: &str = "time stamping";
    let index = i32_at(answer, STAMPING_CLOCK_AT).ok_or_else(short(WHAT))?;
    u32::try_from(index).map_err(|_| wrong(WHAT, "the card has no clock"))
}

/// What the card stamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StampFilter {
    tx_type: u32,
    rx_filter: i32,
}

/// Asks what the card stamps.
///
/// Implements: TOR-CAPAG-015
#[must_use]
pub fn stamp_filter_request() -> Request {
    Request::new(Call::StampFilterRead, &[], STAMP_FILTER_BYTES)
}

impl StampFilter {
    /// The filter in an answer.
    ///
    /// # Errors
    /// The answer is cut short.
    ///
    /// Implements: TOR-CAPAG-015
    pub fn read(answer: &[u8]) -> Result<StampFilter, OsError> {
        const WHAT: &str = "stamp filter";
        Ok(StampFilter {
            tx_type: u32_at(answer, STAMP_TX_TYPE_AT).ok_or_else(short(WHAT))?,
            rx_filter: i32_at(answer, STAMP_RX_FILTER_AT).ok_or_else(short(WHAT))?,
        })
    }

    /// Whether the card stamps every frame it receives.
    ///
    /// Implements: TOR-CAPAG-015
    #[must_use]
    pub fn is_all(&self) -> bool {
        self.rx_filter == STAMP_FILTER_ALL
    }

    /// Asks the card to stamp every frame it receives and to stamp those it sends as before.
    ///
    /// Implements: TOR-CAPAG-015
    #[must_use]
    pub fn all_request(&self) -> Request {
        let mut request =
            Request::new(Call::StampFilterSet, &[0, self.tx_type], STAMP_FILTER_BYTES);
        if let Some(field) = request.bytes.get_mut(STAMP_RX_FILTER_AT..) {
            field.copy_from_slice(&STAMP_FILTER_ALL.to_ne_bytes());
        }
        request
    }
}

#[cfg(test)]
mod tests;
