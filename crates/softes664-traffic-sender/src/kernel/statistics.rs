// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One of the statistics of a driver by its name (`linux/ethtool.h`): how many there are, their names, and
//! then their values, as often as they are asked for.
//!
//! A request names how many it wants. When the driver has another number by then, Linux 7.0 gives none and says 0,
//! without an error (`ethtool_get_stats`); 6.17 gives all that there are and says how many, whatever was asked for.
//! So each request has the room for [`MOST_NAMES`], and an answer with another number than was asked for is none.

/// `ETHTOOL_GSSET_INFO`.
const GET_NAME_COUNT: u32 = 0x37;
/// `ETHTOOL_GSTRINGS`.
const GET_NAMES: u32 = 0x1B;
/// `ETHTOOL_GSTATS`.
const GET_VALUES: u32 = 0x1D;
/// `ETH_SS_STATS`, the names of the statistics among those that a driver has.
const STATISTICS: u32 = 1;
/// The words of a name, `ETH_GSTRING_LEN` bytes.
const NAME_WORDS: usize = 8;
/// The words of a value.
const VALUE_WORDS: usize = 2;
/// The words before the names (`struct ethtool_gstrings`).
const NAMES_AT: usize = 3;
/// The words before the values (`struct ethtool_stats`).
const VALUES_AT: usize = 2;
/// More than any driver has: with more there is no count.
const MOST_NAMES: u32 = 4_096;

/// The request for the number of the statistics.
#[must_use]
pub fn statistics_count_request() -> Vec<u32> {
    // The command, a reserved word, the mask of 64 bits, and the number that is asked for.
    let mask = (1_u64 << STATISTICS).to_ne_bytes();
    let [a, b, c, d, e, f, g, h] = mask;
    let mask = [[a, b, c, d], [e, f, g, h]].map(u32::from_ne_bytes);
    vec![GET_NAME_COUNT, 0, mask[0], mask[1], 0]
}

/// The number of the statistics in the `answer`, never 0.
///
/// # Errors
/// The driver has none: the kernel clears the bit of the mask then.
pub fn statistics_count(answer: &[u32]) -> Result<u32, String> {
    let is_told = answer[2] != 0 || answer[3] != 0;
    let count = answer[4];
    if is_told && (1..=MOST_NAMES).contains(&count) {
        return Ok(count);
    }
    let count = if is_told { count } else { 0 };
    Err(format!("the driver has {count} statistics"))
}

/// The request for the names of the statistics, whose number is `count` ([`statistics_count`]).
#[must_use]
pub fn statistics_names_request(count: u32) -> Vec<u32> {
    let mut words = vec![0; NAMES_AT + MOST_NAMES as usize * NAME_WORDS];
    words[..NAMES_AT].copy_from_slice(&[GET_NAMES, STATISTICS, count]);
    words
}

/// The place of one of the statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statistic {
    place: usize,
    /// How many there are in all.
    count: u32,
}

impl Statistic {
    /// The place of `name` in the `answer` to a request for `count` names.
    ///
    /// # Errors
    /// It is not there once, or their number is another one now.
    pub fn find(name: &str, answer: &[u32], count: u32) -> Result<Statistic, String> {
        whole(answer[2], count)?;
        let is_it = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            let text = bytes.split(|byte| *byte == 0).next();
            text == Some(name.as_bytes())
        };
        let names = &answer[NAMES_AT..].as_chunks::<NAME_WORDS>().0[..count as usize];
        let places: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(_, words)| is_it(&words[..]))
            .map(|(place, _)| place)
            .collect();
        match places[..] {
            [place] => Ok(Statistic { place, count }),
            _ => Err(format!(
                "the driver has {name} {} times among its statistics",
                places.len()
            )),
        }
    }

    /// The request for the values of all.
    #[must_use]
    pub fn request(&self) -> Vec<u32> {
        let mut words = vec![0; VALUES_AT + MOST_NAMES as usize * VALUE_WORDS];
        words[..VALUES_AT].copy_from_slice(&[GET_VALUES, self.count]);
        words
    }

    /// Its value in the `answer`.
    ///
    /// # Errors
    /// There is another number of values now.
    pub fn value(&self, answer: &[u32]) -> Result<u64, String> {
        whole(answer[1], self.count)?;
        let at = VALUES_AT + self.place * VALUE_WORDS;
        let [[a, b, c, d], [e, f, g, h]] = [answer[at], answer[at + 1]].map(u32::to_ne_bytes);
        Ok(u64::from_ne_bytes([a, b, c, d, e, f, g, h]))
    }
}

/// Whether the kernel has given as many as were asked for.
fn whole(given: u32, asked: u32) -> Result<(), String> {
    if given == asked {
        return Ok(());
    }
    Err(format!(
        "the kernel gives {given} statistics, not the {asked} that there were"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer of a kernel with these `names`.
    fn names(names: &[&str]) -> Vec<u32> {
        let count = u32::try_from(names.len()).unwrap();
        let mut words = statistics_names_request(count);
        for (name, at) in names.iter().zip(words[NAMES_AT..].chunks_mut(NAME_WORDS)) {
            let mut bytes = [0; 4 * NAME_WORDS];
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            for (word, bytes) in at.iter_mut().zip(bytes.as_chunks().0) {
                *word = u32::from_ne_bytes(*bytes);
            }
        }
        words
    }

    #[test]
    fn the_number_of_the_statistics_is_asked_for_and_read() {
        let mut words = statistics_count_request();
        let mask: Vec<u8> = words[2..4].iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(mask, 2_u64.to_ne_bytes());
        assert_eq!((words[0], words.len()), (0x37, 5));
        assert!(statistics_count(&words).is_err());
        words[4] = 91;
        assert_eq!(statistics_count(&words), Ok(91));
        words[4] = u32::MAX;
        assert!(statistics_count(&words).is_err());
        words[2..].copy_from_slice(&[0, 0, 91]);
        assert!(statistics_count(&words).is_err(), "no such names");
    }

    #[test]
    fn a_name_is_found_when_it_is_there_once() {
        let find = |name, all: &[&str]| {
            let count = u32::try_from(all.len()).unwrap();
            Statistic::find(name, &names(all), count)
        };
        let all = ["rx_packets", "tx_packets", "tx_packets_phy", "os2bmc_tx"];
        let found = find("tx_packets", &all);
        assert_eq!(found, Ok(Statistic { place: 1, count: 4 }));
        assert!(find("tx_bytes", &all).is_err());
        assert!(find("tx_packets", &["tx_packets", "tx_packets"]).is_err());
        // One that fills its place has no 0 at its end.
        let long = "a".repeat(32);
        assert!(find(&long, &[&long]).is_ok());
        // Their number has changed, and the kernel has given none.
        let mut none = statistics_names_request(4);
        none[2] = 0;
        assert!(Statistic::find("tx_packets", &none, 4).is_err());
    }

    #[test]
    fn a_value_is_read_from_an_answer_of_the_right_size() {
        let statistic = Statistic { place: 1, count: 3 };
        let mut words = statistic.request();
        assert_eq!(words[..2], [0x1D, 3]);
        let sent = 0x0102_0304_0506_0708_u64;
        let bytes: Vec<u8> = [7, sent, 9].iter().flat_map(|n| n.to_ne_bytes()).collect();
        for (word, bytes) in words[2..].iter_mut().zip(bytes.as_chunks().0) {
            *word = u32::from_ne_bytes(*bytes);
        }
        assert_eq!(statistic.value(&words), Ok(sent));
    }

    /// Linux 7.0 says 0, changes nothing behind that and reports no error; 6.17 gives as many as there are.
    #[test]
    fn a_wrong_size_is_no_count() {
        let statistic = Statistic { place: 1, count: 3 };
        for given in [0, 2, 4] {
            let mut words = statistic.request();
            words[1] = given;
            assert!(statistic.value(&words).is_err(), "{given}");
            let mut words = names(&["rx_packets", "tx_packets", "tx_bytes"]);
            words[2] = given;
            assert!(Statistic::find("tx_packets", &words, 3).is_err(), "{given}");
        }
    }

    /// The kernel may write as many as the driver has by then.
    #[test]
    fn a_request_has_the_room_for_the_most() {
        let statistic = Statistic { place: 0, count: 1 };
        let most = MOST_NAMES as usize;
        assert_eq!(statistic.request().len() * 4, 8 + most * 8);
        assert_eq!(statistics_names_request(1).len() * 4, 12 + most * 32);
    }
}
