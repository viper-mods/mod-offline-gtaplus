//! Offline GTA+ Entitlement (`viper_offline_gtaplus`): activates GTA+ membership state
//! through GTA VI `1.0.2.1`'s own `rlScMembership::SetMembershipInfo` event pipeline
//! (zero code patches) so GTA+ subscribers on offline PC runtimes (VODKA, Darner, LARP,
//! VIctory) can unlock *"Collect your Venturas BLVD Elegy"* (`0x93812CA8`) after Chapter 3's
//! *"Car Service"* (`0x2A54BD24`) along with the Caledonia Boulevard Garage and weapon locker.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

extern crate alloc;

mod entitlement;

use alloc::format;
#[cfg(not(test))]
use alloc::rc::Rc;
use alloc::string::String;
#[cfg(not(test))]
use alloc::vec;
use alloc::vec::Vec;
#[cfg(not(test))]
use core::cell::{Cell, RefCell};

#[cfg(not(test))]
use viper::commands::Args;
#[cfg(not(test))]
use viper::menu::{Event, Menu, MenuHandler, Page, Row};
#[cfg(not(test))]
use viper::{Error, Flow, Game, Key, Mod, Model, Result, ScriptHandle, TaskId, Vec3};
#[cfg(test)]
use viper::{TaskId, Vec3};

use crate::entitlement::{
    entitlement_state_label, format_preset_short, sub_status_label, BuildCheck, Diagnostics,
    VehiclePresetEntry,
};
#[cfg(not(test))]
use crate::entitlement::{HASH_APPLY_VEHICLE_PRESET_BY_HASH, MODEL_ELEGY_HASH};

#[cfg(not(test))]
viper::register!(register);

const MOD_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Persisted toggle key in `mods/viper-offline-gtaplus/store.txt` (defaults to ON).
const KEY_ENABLED: &str = "offline_gtaplus.enabled";

/// Lightweight 1 Hz watcher interval (no-op once already applied).
const WATCH_MS: u64 = 1000;

/// Verified Caledonia Boulevard Garage location in Crosstown (`pois.rs`).
const CALEDONIA_GARAGE_POS: Vec3 = Vec3::new(-670.70, 1385.50, 3.70);

/// Distance in front of the player to place a spawned Elegy.
const SPAWN_FORWARD_M: f32 = 5.5;

const PAGE_MAIN: u32 = 0;

const ROW_TOGGLE: usize = 0;
const ROW_STATUS: usize = 1;
const ROW_REAPPLY: usize = 2;
const ROW_WARP_GARAGE: usize = 3;
const ROW_SPAWN_ELEGY: usize = 4;
const ROW_ELEGY_PRESET: usize = 5;

struct State {
    enabled: bool,
    build_check: BuildCheck,
    watcher: Option<TaskId>,
    last_logged_not_ready: bool,
    last_tick_refresh_ms: u64,
    elegy_presets: Vec<VehiclePresetEntry>,
    elegy_presets_logged: bool,
    /// `0..elegy_presets.len()` selects that preset; `elegy_presets.len()` means plain Stock.
    selected_preset_idx: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            enabled: true,
            build_check: BuildCheck::Unchecked,
            watcher: None,
            last_logged_not_ready: false,
            last_tick_refresh_ms: 0,
            elegy_presets: Vec::new(),
            elegy_presets_logged: false,
            selected_preset_idx: 0,
        }
    }
}

impl State {
    fn selected_preset(&self) -> Option<VehiclePresetEntry> {
        self.elegy_presets.get(self.selected_preset_idx).copied()
    }

    fn cycle_preset(&mut self) {
        let total = self.elegy_presets.len() + 1; // +1 for explicit "Stock (None)" option
        self.selected_preset_idx = (self.selected_preset_idx + 1) % total;
    }

    fn preset_row_detail(&self) -> String {
        if self.elegy_presets.is_empty() {
            return String::from("auto (waiting)");
        }
        if let Some(p) = self.selected_preset() {
            format!(
                "{}/{}: {}",
                self.selected_preset_idx + 1,
                self.elegy_presets.len(),
                format_preset_short(&p)
            )
        } else {
            String::from("Stock (no preset)")
        }
    }
}

fn format_status_detail(d: &Diagnostics) -> String {
    if !d.build_ok {
        return String::from("BUILD MISMATCH");
    }
    let mem = if d.has_membership && d.is_valid { "ACTIVE" } else { "OFF" };
    let ent = d
        .entitlement_state_sub
        .map(entitlement_state_label)
        .unwrap_or("N/A");
    format!("{mem} | {ent}")
}

fn format_status_description(d: &Diagnostics) -> String {
    let gamer = d
        .local_gamer
        .map(|g| format!("{g}"))
        .unwrap_or_else(|| String::from("-"));
    let ent = d
        .entitlement_state_sub
        .map(entitlement_state_label)
        .unwrap_or("N/A");
    let unl = match d.unlock_sub {
        Some(true) => "YES",
        Some(false) => "NO",
        None => "N/A",
    };
    let sub = d.sub_status.map(sub_status_label).unwrap_or("N/A");
    let store_bit = match d.store_sub_active_bit {
        Some(true) => "1",
        Some(false) => "0",
        None => "null",
    };
    format!(
        "Gamer={gamer} Mem={} Valid={} St={} | Ent(sub)={ent} | Unlock(01BAD7D5)={unl} | SubSt={sub} (store={store_bit}) | Bit18={} | Detours={}",
        if d.has_membership { 1 } else { 0 },
        if d.is_valid { 1 } else { 0 },
        d.mem_state,
        if d.flags_bit18 { 1 } else { 0 },
        d.hooked_prologues,
    )
}

#[cfg(not(test))]
fn ensure_elegy_presets(state: &Rc<RefCell<State>>) {
    let need_scan = state.borrow().elegy_presets.is_empty();
    if !need_scan {
        return;
    }
    let found = entitlement::discover_elegy_presets();
    if found.is_empty() {
        return;
    }
    let mut st = state.borrow_mut();
    if !st.elegy_presets_logged {
        st.elegy_presets_logged = true;
        viper::log!(
            "offline_gtaplus: discovered {} preset(s) for '90 Annis Elegy (0x{MODEL_ELEGY_HASH:016X}):",
            found.len()
        );
        for (i, p) in found.iter().enumerate() {
            viper::log!(
                "offline_gtaplus:   [{i}] preset=0x{:08X} item=0x{:08X} mods={} custom={}",
                p.preset_hash,
                p.item_hash,
                p.mod_count,
                p.is_non_default
            );
        }
    }
    st.elegy_presets = found;
    st.selected_preset_idx = 0;
}

#[cfg(not(test))]
fn apply_and_log(g: &Game<'_>, state: &Rc<RefCell<State>>, desired: bool, force: bool, notify: bool) {
    use crate::entitlement::{apply_membership, read_diagnostics, ApplyOutcome};

    let outcome = {
        let mut st = state.borrow_mut();
        apply_membership(&mut st.build_check, desired, force)
    };

    match outcome {
        ApplyOutcome::Applied { gamer, active } => {
            state.borrow_mut().last_logged_not_ready = false;
            ensure_elegy_presets(state);
            let diag = {
                let mut st = state.borrow_mut();
                read_diagnostics(g, &mut st.build_check)
            };
            viper::log!(
                "offline_gtaplus: applied active={active} gamer={gamer} | {}",
                format_status_description(&diag)
            );
            if notify {
                let msg = if active {
                    format!("Offline GTA+ Entitlement: ACTIVE ({})", format_status_detail(&diag))
                } else {
                    String::from("Offline GTA+ Entitlement: OFF")
                };
                let _ = g.notify(&msg);
            }
        }
        ApplyOutcome::AlreadySet { gamer, active } => {
            state.borrow_mut().last_logged_not_ready = false;
            ensure_elegy_presets(state);
            if notify {
                let diag = {
                    let mut st = state.borrow_mut();
                    read_diagnostics(g, &mut st.build_check)
                };
                viper::log!(
                    "offline_gtaplus: already active={active} gamer={gamer} | {}",
                    format_status_description(&diag)
                );
                let _ = g.notify(&format!(
                    "Offline GTA+ already {} ({})",
                    if active { "ACTIVE" } else { "OFF" },
                    format_status_detail(&diag)
                ));
            }
        }
        ApplyOutcome::NotReady(reason) => {
            let mut st = state.borrow_mut();
            if !st.last_logged_not_ready || notify {
                st.last_logged_not_ready = true;
                viper::log!("offline_gtaplus: waiting ({reason})");
            }
            if notify {
                let _ = g.notify(&format!("Offline GTA+ waiting: {reason}"));
            }
        }
        ApplyOutcome::BuildMismatch(site) => {
            if notify {
                let _ = g.notify(&format!(
                    "Offline GTA+ disabled: build mismatch at {site} (see viper.log)"
                ));
            }
        }
    }
}

#[cfg(not(test))]
fn warp_to_caledonia_garage(g: &Game<'_>) -> Result<()> {
    let me = g.player()?;
    me.teleport(CALEDONIA_GARAGE_POS)?;
    let _ = g.notify("Warped to Caledonia Boulevard Garage (Crosstown)");
    Ok(())
}

#[cfg(not(test))]
fn apply_vehicle_preset(g: &Game<'_>, veh: ScriptHandle, preset_hash: u32) {
    // SAFETY: Verified GTA VI 1.0.2.1 native `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH`.
    unsafe {
        let mut a = Args::new();
        a.handle(veh).u32(preset_hash);
        let _ = g.call_by_hash(HASH_APPLY_VEHICLE_PRESET_BY_HASH, &a, 0);
    }
}

#[cfg(not(test))]
fn spawn_venturas_elegy(g: &Game<'_>, state: &Rc<RefCell<State>>) -> Result<()> {
    ensure_elegy_presets(state);
    let chosen = state.borrow().selected_preset();
    let model = g
        .find_vehicle_models("elegy")
        .into_iter()
        .next()
        .map(|v| v.model)
        .unwrap_or_else(|| Model::from_hash(MODEL_ELEGY_HASH));

    let _ = g.request_model(model);
    let spawned: Rc<Cell<Option<ScriptHandle>>> = Rc::new(Cell::new(None));
    let spawned_in = Rc::clone(&spawned);

    g.sequence("offline_gtaplus/spawn_elegy")
        .require(5_000, move |g| g.is_model_loaded(model).unwrap_or(false))
        .then(move |g| {
            let me = g.player()?;
            let pos = me.position()?;
            let heading = me.heading()?;
            let fwd = viper_rt::math::forward(heading);
            let at = Vec3::new(
                pos.x + fwd.x * SPAWN_FORWARD_M,
                pos.y + fwd.y * SPAWN_FORWARD_M,
                pos.z + 0.5,
            );
            let veh = g.spawn_vehicle(model, at, heading)?;
            let _ = veh.set_engine_on(true, true, false);
            if let Ok(vh) = veh.entity().handle() {
                spawned_in.set(Some(vh));
                if let Some(p) = chosen {
                    apply_vehicle_preset(g, vh, p.preset_hash);
                }
            }
            Ok(())
        })
        .wait(400)
        .then(move |g| {
            let vh = spawned.get().ok_or(Error::NotFound)?;
            if let Some(p) = chosen {
                apply_vehicle_preset(g, vh, p.preset_hash);
                viper::log!(
                    "offline_gtaplus: spawned Venturas BLVD Elegy with preset=0x{:08X} (mods={}, custom={})",
                    p.preset_hash,
                    p.mod_count,
                    p.is_non_default
                );
                let _ = g.notify(&format!(
                    "Spawned Venturas BLVD Elegy (preset 0x{:08X})",
                    p.preset_hash
                ));
            } else {
                viper::log!("offline_gtaplus: spawned stock '90 Annis Elegy (no preset applied)");
                let _ = g.notify("Spawned '90 Annis Elegy (Stock)");
            }
            if let Some(veh) = g.vehicle_from_handle(vh) {
                let _ = veh.set_engine_on(true, true, false);
            }
            Ok(())
        })
        .start();

    Ok(())
}

#[cfg(not(test))]
struct EntitlementMenu {
    state: Rc<RefCell<State>>,
}

#[cfg(not(test))]
impl EntitlementMenu {
    fn build_rows(&self, g: &Game<'_>) -> alloc::vec::Vec<Row> {
        ensure_elegy_presets(&self.state);
        let (enabled, diag, preset_detail, spawn_detail) = {
            let mut st = self.state.borrow_mut();
            let enabled = st.enabled;
            let diag = entitlement::read_diagnostics(g, &mut st.build_check);
            let preset_detail = st.preset_row_detail();
            let spawn_detail = st
                .selected_preset()
                .map(|p| format!("0x{:08X}", p.preset_hash))
                .unwrap_or_else(|| String::from("stock"));
            (enabled, diag, preset_detail, spawn_detail)
        };
        vec![
            Row::toggle("GTA+ Offline Entitlement", enabled).description(
                "Activates GTA+ via the game's native rlScMembership pipeline (zero code patches). Unlocks 'Collect your Venturas BLVD Elegy' + Caledonia Blvd Garage after Chapter 3's Car Service.",
            ),
            Row::action("Live Status")
                .detail(format_status_detail(&diag))
                .description(format_status_description(&diag)),
            Row::action("Re-Apply Entitlement Now")
                .detail("APPLY")
                .description(
                    "Forces a native rlScMembership::SetMembershipInfo broadcast and logs full entitlement diagnostics to viper.log.",
                ),
            Row::action("Warp to Caledonia Blvd Garage")
                .detail("-671, 1386")
                .description(
                    "Teleports to Caledonia Boulevard Garage in Crosstown (-670.7, 1385.5, 3.7) to collect the Venturas BLVD Elegy & use the weapon locker.",
                ),
            Row::action("Spawn Venturas BLVD Elegy")
                .detail(spawn_detail)
                .description(
                    "Streams '90 Annis Elegy and applies the selected Standout vehicle preset via VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH (one click, no cheats stat).",
                ),
            Row::action("Elegy Preset")
                .detail(preset_detail)
                .description(
                    "Auto-discovered from GTA VI's live CVehiclePresetManager (non-default high-mod Standout preset selected first). Select to cycle presets.",
                ),
        ]
    }
}

#[cfg(not(test))]
impl MenuHandler for EntitlementMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        self.state.borrow_mut().last_tick_refresh_ms = g.now_ms();
        Ok(Page::new(
            PAGE_MAIN,
            format!("Offline GTA+ Entitlement v{MOD_VERSION}"),
            self.build_rows(g),
        ))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        match event {
            Event::Toggled {
                page: PAGE_MAIN,
                row: ROW_TOGGLE,
                on,
            } => {
                self.state.borrow_mut().enabled = on;
                let _ = g.store().set(KEY_ENABLED, if on { "true" } else { "false" });
                apply_and_log(g, &self.state, on, true, true);
                if let Some(p) = menu.page_mut() {
                    p.set_rows(self.build_rows(g));
                }
            }
            Event::Selected {
                page: PAGE_MAIN,
                row,
            } => match row {
                ROW_STATUS => {
                    let diag = {
                        let mut st = self.state.borrow_mut();
                        entitlement::read_diagnostics(g, &mut st.build_check)
                    };
                    viper::log!("offline_gtaplus: status | {}", format_status_description(&diag));
                    let _ = g.notify(&format_status_detail(&diag));
                    if let Some(p) = menu.page_mut() {
                        p.set_rows(self.build_rows(g));
                    }
                }
                ROW_REAPPLY => {
                    let enabled = self.state.borrow().enabled;
                    apply_and_log(g, &self.state, enabled, true, true);
                    if let Some(p) = menu.page_mut() {
                        p.set_rows(self.build_rows(g));
                    }
                }
                ROW_WARP_GARAGE => {
                    warp_to_caledonia_garage(g)?;
                    menu.close();
                }
                ROW_SPAWN_ELEGY => {
                    spawn_venturas_elegy(g, &self.state)?;
                }
                ROW_ELEGY_PRESET => {
                    ensure_elegy_presets(&self.state);
                    self.state.borrow_mut().cycle_preset();
                    let label = self.state.borrow().preset_row_detail();
                    let _ = g.notify(&format!("Elegy Preset: {label}"));
                    if let Some(p) = menu.page_mut() {
                        p.set_rows(self.build_rows(g));
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }

    fn tick(&mut self, g: &Game<'_>, menu: &mut Menu) {
        let now = g.now_ms();
        let should_refresh = {
            let mut st = self.state.borrow_mut();
            if now.saturating_sub(st.last_tick_refresh_ms) >= WATCH_MS {
                st.last_tick_refresh_ms = now;
                true
            } else {
                false
            }
        };
        if should_refresh {
            if let Some(p) = menu.page_mut() {
                if p.id == PAGE_MAIN {
                    p.set_rows(self.build_rows(g));
                }
            }
        }
    }
}

#[cfg(not(test))]
fn register(m: &mut Mod) {
    let state = Rc::new(RefCell::new(State::default()));

    // Standardized mod menu (unbound default — VIper Launcher auto-assigns a free F5-F12 key).
    m.mod_menu(EntitlementMenu {
        state: Rc::clone(&state),
    });

    // Optional unbound actions for players who want direct hotkeys in Key Bindings.
    {
        let st = Rc::clone(&state);
        m.action("reapply_entitlement", Key::None, move |g| {
            let enabled = st.borrow().enabled;
            apply_and_log(g, &st, enabled, true, true);
            Ok(())
        });
    }
    m.action("warp_caledonia_garage", Key::None, |g| {
        warp_to_caledonia_garage(g)
    });
    {
        let st = Rc::clone(&state);
        m.action("spawn_elegy", Key::None, move |g| {
            spawn_venturas_elegy(g, &st)
        });
    }

    // Apply on start (default ON when installed, persisted via g.store()) + lightweight 1 Hz guard.
    {
        let st = Rc::clone(&state);
        m.on_start(move |g| {
            let enabled = g.store().get_bool(KEY_ENABLED).unwrap_or(true);
            st.borrow_mut().enabled = enabled;
            viper::log!("offline_gtaplus v{MOD_VERSION}: started (enabled={enabled})");
            if enabled {
                apply_and_log(g, &st, true, false, false);
            }
            let watcher_st = Rc::clone(&st);
            let task = g.every(WATCH_MS, move |g| {
                let on = watcher_st.borrow().enabled;
                if on {
                    apply_and_log(g, &watcher_st, true, false, false);
                }
                Ok(Flow::Continue)
            });
            st.borrow_mut().watcher = Some(task);
            Ok(())
        });
    }

    // Clean unload: cancel watcher, keep entitlement state consistent so saves aren't disrupted.
    {
        let st = Rc::clone(&state);
        m.on_unload(move |g| {
            if let Some(id) = st.borrow_mut().watcher.take() {
                g.cancel(id);
            }
            viper::log!("offline_gtaplus: unloaded cleanly");
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn status_formatting_is_clear() {
        let mut d = Diagnostics::default();
        assert_eq!(format_status_detail(&d), "BUILD MISMATCH");

        d.build_ok = true;
        d.local_gamer = Some(0);
        d.has_membership = true;
        d.is_valid = true;
        d.mem_state = 2;
        d.entitlement_state_sub = Some(4);
        d.unlock_sub = Some(true);
        d.sub_status = Some(0);
        d.flags_bit18 = true;
        d.hooked_prologues = 1;

        assert_eq!(format_status_detail(&d), "ACTIVE | ENTITLED(4)");
        let desc = format_status_description(&d);
        assert!(desc.contains("Gamer=0"));
        assert!(desc.contains("Ent(sub)=ENTITLED(4)"));
        assert!(desc.contains("Unlock(01BAD7D5)=YES"));
        assert!(desc.contains("SubSt=NONE(0)"));
        assert!(desc.contains("Bit18=1"));
        assert!(desc.contains("Detours=1"));
    }

    #[test]
    fn preset_selector_cycles_presets_and_stock() {
        let mut st = State::default();
        assert_eq!(st.preset_row_detail(), "auto (waiting)");
        st.elegy_presets = vec![
            VehiclePresetEntry {
                preset_hash: 0xABCD_1234,
                item_hash: 0xF856_EFDB,
                mod_count: 24,
                is_non_default: true,
            },
            VehiclePresetEntry {
                preset_hash: 0x1111_2222,
                item_hash: 0xF856_EFDB,
                mod_count: 4,
                is_non_default: false,
            },
        ];
        assert_eq!(st.selected_preset().unwrap().preset_hash, 0xABCD_1234);
        assert_eq!(st.preset_row_detail(), "1/2: 0xABCD1234 (24m, Custom)");
        st.cycle_preset();
        assert_eq!(st.selected_preset().unwrap().preset_hash, 0x1111_2222);
        st.cycle_preset();
        assert_eq!(st.selected_preset(), None);
        assert_eq!(st.preset_row_detail(), "Stock (no preset)");
        st.cycle_preset();
        assert_eq!(st.selected_preset().unwrap().preset_hash, 0xABCD_1234);
    }
}
