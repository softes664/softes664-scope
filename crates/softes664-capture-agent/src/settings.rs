// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The settings of the interface that a recording needs (TOR-CAPAG-017, 024): one receive queue, so
//! that the order of the file is that of the wire; frames neither merged nor without their tag; no
//! damaged frame and no FCS delivered; no frame steered to another processor.
//!
//! Input: the settings as the system reads them. Output: the settings as a recording needs them, only
//! the wrong ones changed, or the refusal that names one that stays wrong. They are not put back at
//! the end.

use crate::driver::KnownDriver;
use crate::ends::{OsError, Refusal};
use crate::system::{Setting, System};

/// Every setting, in the order in which it is made. The packet steering comes last, since a new
/// queue count can bring queues with a steering of their own.
const ALL: [Setting; 8] = [
    Setting::Queues,
    Setting::Gro,
    Setting::Lro,
    Setting::VlanStrip,
    Setting::RxFcs,
    Setting::RxAll,
    Setting::RpsCpus,
    Setting::RpsFlowCnt,
];

/// The setting with the value it must have, as a refusal names it.
///
/// Implements: TOR-CAPAG-017
fn name(setting: Setting) -> &'static str {
    match setting {
        Setting::Queues => "one receive queue",
        Setting::Gro => "GRO off",
        Setting::Lro => "LRO off",
        Setting::VlanStrip => "VLAN stripping off",
        Setting::RxFcs => "rx-fcs off",
        Setting::RxAll => "rx-all off",
        Setting::RpsCpus => "rps_cpus 0 of every receive queue",
        Setting::RpsFlowCnt => "rps_flow_cnt 0 of every receive queue",
    }
}

/// The refusal for `setting`, which is wrong for the reason `why`.
///
/// Implements: TOR-CAPAG-017
fn refusal(setting: Setting, why: &impl ToString) -> Refusal {
    Refusal::Setting {
        setting: name(setting).to_owned(),
        why: why.to_string(),
    }
}

/// Makes every setting of a card of `driver` as a recording needs it, then reads all of them back.
///
/// # Errors
/// The refusal that names the setting that cannot be read or changed, or that is still wrong after
/// its change.
///
/// Implements: TOR-CAPAG-017, TOR-CAPAG-024
pub fn make(driver: KnownDriver, system: &mut impl System) -> Result<(), Refusal> {
    let refused = |setting| move |error: OsError| refusal(setting, &error);
    for setting in ALL {
        if !system.is_right(setting).map_err(refused(setting))? {
            system.correct(driver, setting).map_err(refused(setting))?;
        }
    }
    for setting in ALL {
        if !system.is_right(setting).map_err(refused(setting))? {
            return Err(refusal(setting, &"still not so when read back"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
