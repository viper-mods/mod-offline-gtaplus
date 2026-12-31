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

/// Lightweight watcher interval (2 s while syncing; pure no-op once Unlock+Bit18 are active).
const WATCH_MS: u64 = 2000;
/// Menu live-status refresh interval while the menu is open.
const MENU_REFRESH_MS: u64 = 1000;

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
    last_logged_syncing: bool,
    last_logged_full_active: bool,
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
            last_logged_syncing: false,
            last_logged_full_active: false,
            last_tick_refresh_ms: 0,
            elegy_presets: Vec::new(),
            elegy_presets_logged: false,
            selected_preset_idx: 0,
        }
    }
}

impl State {
    fn selected_preset(&self) -> Option<VehiclePresetEntry> {
        if self.elegy_presets.is_empty() {
            // Even before live preset enumeration finishes, default to the verified
            // Venturas BLVD Elegy preset hash (0xCBDEC502).
            return Some(VehiclePresetEntry::venturas_blvd_fallback());
        }
        self.elegy_presets.get(self.selected_preset_idx).copied()
    }

    fn cycle_preset(&mut self) {
        if self.elegy_presets.is_empty() {
            self.elegy_presets.push(VehiclePresetEntry::venturas_blvd_fallback());
        }
        let total = self.elegy_presets.len() + 1; // +1 for explicit "Stock (no preset)" option
        self.selected_preset_idx = (self.selected_preset_idx + 1) % total;
    }

    fn preset_row_detail(&self) -> String {
        if self.elegy_presets.is_empty() {
            return format_preset_short(&VehiclePresetEntry::venturas_blvd_fallback());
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
    let state = if d.is_fully_active() {
        "FULL ACTIVE"
    } else if d.has_membership && d.is_valid {
        "SYNCING"
    } else {
        "OFF"
    };
    let ent = d
        .entitlement_state_sub
        .map(entitlement_state_label)
        .unwrap_or("N/A");
    format!("{state} | {ent}")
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
    let unl_alt = match d.unlock_sub_alt {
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
        "Gamer={gamer} Mem={} Valid={} St={} | Ent(sub)={ent} | Unlock(01BAD7D5)={unl} Alt(4746FC61)={unl_alt} | Bits(Spec/VC/Pre/GTA+)={}/{}/{}/{} | SubSt={sub} (store={store_bit}) | Detours={} | Garage unlocks after Ch.3 Car Service",
        if d.has_membership { 1 } else { 0 },
        if d.is_valid { 1 } else { 0 },
        d.mem_state,
        if d.flags_bit15_spec_ed { 1 } else { 0 },
        if d.flags_bit16_vc_pack { 1 } else { 0 },
        if d.flags_bit17_preorder { 1 } else { 0 },
        if d.flags_bit18 { 1 } else { 0 },
        d.hooked_prologues,
    )
}

#[cfg(not(test))]
fn ensure_elegy_presets(state: &Rc<RefCell<State>>) {
    let need_scan = state.borrow().elegy_presets.len() <= 1;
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
            "offline_gtaplus: discovered {} preset(s) for '90 Annis Elegy (0x{MODEL_ELEGY_HASH:016X}); index 0 = 0x{:08X}",
            found.len(),
            found[0].preset_hash
        );
    }
    st.elegy_presets = found;
    if st.selected_preset_idx > st.elegy_presets.len() {
        st.selected_preset_idx = 0;
    }
}

#[cfg(not(test))]
fn apply_and_log(g: &Game<'_>, state: &Rc<RefCell<State>>, desired: bool, force: bool, notify: bool) {
    use crate::entitlement::{apply_membership, read_diagnostics, ApplyOutcome};

    let outcome = {
        let mut st = state.borrow_mut();
        apply_membership(g, &mut st.build_check, desired, force)
    };

    match outcome {
        ApplyOutcome::Applied { gamer, active } => {
            ensure_elegy_presets(state);
            let diag = {
                let mut st = state.borrow_mut();
                st.last_logged_not_ready = false;
                read_diagnostics(g, &mut st.build_check)
            };
            let full = diag.is_fully_active();
            let should_log = {
                let mut st = state.borrow_mut();
                if !active {
                    st.last_logged_syncing = false;
                    st.last_logged_full_active = false;
                    true
                } else if full {
                    let first = !st.last_logged_full_active;
                    st.last_logged_full_active = true;
                    st.last_logged_syncing = false;
                    first || force || notify
                } else {
                    let first = !st.last_logged_syncing;
                    st.last_logged_syncing = true;
                    first || force || notify
                }
            };
            if should_log {
                viper::log!(
                    "offline_gtaplus: applied active={active} full={full} gamer={gamer} | {}",
                    format_status_description(&diag)
                );
            }
            if notify {
                let msg = if active {
                    format!("Offline GTA+ Entitlement: {}", format_status_detail(&diag))
                } else {
                    String::from("Offline GTA+ Entitlement: OFF")
                };
                let _ = g.notify(&msg);
            }
        }
        ApplyOutcome::AlreadySet { gamer, active } => {
            ensure_elegy_presets(state);
            let need_log = {
                let mut st = state.borrow_mut();
                st.last_logged_not_ready = false;
                if active && !st.last_logged_full_active {
                    st.last_logged_full_active = true;
                    st.last_logged_syncing = false;
                    true
                } else {
                    notify
                }
            };
            if need_log {
                let diag = {
                    let mut st = state.borrow_mut();
                    read_diagnostics(g, &mut st.build_check)
                };
                viper::log!(
                    "offline_gtaplus: active={active} full={} gamer={gamer} | {}",
                    diag.is_fully_active(),
                    format_status_description(&diag)
                );
                if notify {
                    let _ = g.notify(&format!(
                        "Offline GTA+ already {} ({})",
                        if active { "ACTIVE" } else { "OFF" },
                        format_status_detail(&diag)
                    ));
                }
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
fn apply_vehicle_preset_safe(
    g: &Game<'_>,
    veh_ptr: usize,
    veh: ScriptHandle,
    preset_hash: u32,
) -> bool {
    if !entitlement::vehicle_has_mod_component(veh_ptr) {
        viper::log!(
            "offline_gtaplus: skipping preset 0x{preset_hash:08X} — vehicle 0x{veh_ptr:X} lacks ECS mod component 0x1E"
        );
        return false;
    }
    // SAFETY: Verified GTA VI 1.0.2.1 native `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH`,
    // guarded by `vehicle_has_mod_component` so `0x143815DCB` can never dereference NULL.
    unsafe {
        let mut a = Args::new();
        a.handle(veh).u32(preset_hash);
        let _ = g.call_by_hash(HASH_APPLY_VEHICLE_PRESET_BY_HASH, &a, 0);
    }
    true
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
    let req_id: Rc<Cell<Option<u32>>> = Rc::new(Cell::new(None));
    let req_id_poll = Rc::clone(&req_id);
    let spawned_ptr: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let spawned_ptr_apply = Rc::clone(&spawned_ptr);
    let spawned_ptr_final = Rc::clone(&spawned_ptr);
    let spawned_handle: Rc<Cell<Option<ScriptHandle>>> = Rc::new(Cell::new(None));
    let spawned_handle_final = Rc::clone(&spawned_handle);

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
            let Some(id) = entitlement::request_full_vehicle(model.hash(), at, heading) else {
                let _ = g.notify("Could not request Venturas BLVD Elegy (pool busy)");
                return Err(Error::Refused("vehicle request refused"));
            };
            req_id.set(Some(id));
            viper::log!(
                "offline_gtaplus: requested full-ECS '90 Annis Elegy (req={id}) at ({:.1}, {:.1}, {:.1})",
                at.x,
                at.y,
                at.z
            );
            Ok(())
        })
        .require(10_000, move |_g| {
            let Some(id) = req_id_poll.get() else {
                return true;
            };
            match entitlement::poll_full_vehicle(id) {
                Some(None) => false,
                Some(Some(ptr)) => {
                    spawned_ptr.set(ptr);
                    true
                }
                None => {
                    entitlement::forget_full_vehicle(id);
                    req_id_poll.set(None);
                    true
                }
            }
        })
        .then(move |g| {
            let ptr = spawned_ptr_apply.get();
            if ptr == 0 {
                let _ = g.notify("Venturas BLVD Elegy request timed out");
                return Err(Error::NotFound);
            }
            // SAFETY: `ptr` was just returned by RAGE9's own `VehicleCreate_AsyncRequest`.
            let raw_h = unsafe { viper_rt::engine::script_handle(ptr) };
            if raw_h[0] == 0 {
                return Err(Error::Refused("vehicle has no script handle"));
            }
            let vh = ScriptHandle(raw_h);
            spawned_handle.set(Some(vh));
            if let Some(veh) = g.vehicle_from_handle(vh) {
                let _ = veh.set_engine_on(true, true, false);
            }
            if let Some(p) = chosen {
                let ok = apply_vehicle_preset_safe(g, ptr, vh, p.preset_hash);
                viper::log!(
                    "offline_gtaplus: built full-ECS Elegy 0x{ptr:X}; preset=0x{:08X} applied={ok}",
                    p.preset_hash
                );
            }
            Ok(())
        })
        .wait(400)
        .then(move |g| {
            let ptr = spawned_ptr_final.get();
            let vh = spawned_handle_final.get().ok_or(Error::NotFound)?;
            let Some(veh) = g.vehicle_from_handle(vh) else {
                return Err(Error::NotFound);
            };
            if let Some(p) = chosen {
                let ok = apply_vehicle_preset_safe(g, ptr, vh, p.preset_hash);
                viper::log!(
                    "offline_gtaplus: re-applied preset=0x{:08X} ({}) ok={ok}",
                    p.preset_hash,
                    format_preset_short(&p)
                );
                if ok {
                    let _ = g.notify(&format!("Spawned {}", format_preset_short(&p)));
                } else {
                    let _ = g.notify("Spawned '90 Annis Elegy (preset skipped: no mod component)");
                }
            } else {
                viper::log!("offline_gtaplus: spawned stock '90 Annis Elegy (no preset applied)");
                let _ = g.notify("Spawned '90 Annis Elegy (Stock)");
            }
            let _ = veh.set_engine_on(true, true, false);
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
                    "Requests a full-ECS '90 Annis Elegy via RAGE9's async vehicle factory and applies the Venturas BLVD Elegy preset (0xCBDEC502) via VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH.",
                ),
            Row::action("Elegy Preset")
                .detail(preset_detail)
                .description(
                    "Defaults to the verified Venturas BLVD Elegy (0xCBDEC502). Select to cycle all discovered '90 Annis Elegy presets or Stock.",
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
            if now.saturating_sub(st.last_tick_refresh_ms) >= MENU_REFRESH_MS {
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
    use crate::entitlement::PRESET_VENTURAS_BLVD_ELEGY;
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
        d.entitlement_state_sub = Some(5);
        d.unlock_sub = Some(false);
        d.flags_bit18 = false;
        assert_eq!(format_status_detail(&d), "SYNCING | MOUNTED(5)");

        d.unlock_sub = Some(true);
        d.unlock_sub_alt = Some(false);
        d.sub_status = Some(0);
        d.flags_bit16_vc_pack = true;
        d.flags_bit18 = true;
        d.hooked_prologues = 1;

        assert_eq!(format_status_detail(&d), "FULL ACTIVE | MOUNTED(5)");
        let desc = format_status_description(&d);
        assert!(desc.contains("Gamer=0"));
        assert!(desc.contains("Ent(sub)=MOUNTED(5)"));
        assert!(desc.contains("Unlock(01BAD7D5)=YES"));
        assert!(desc.contains("Bits(Spec/VC/Pre/GTA+)=0/1/0/1"));
        assert!(desc.contains("SubSt=NONE(0)"));
        assert!(desc.contains("Detours=1"));
    }

    #[test]
    fn preset_selector_defaults_to_venturas_blvd_and_cycles() {
        let mut st = State::default();
        assert_eq!(
            st.selected_preset().unwrap().preset_hash,
            PRESET_VENTURAS_BLVD_ELEGY
        );
        assert_eq!(st.preset_row_detail(), "Venturas BLVD (0xCBDEC502)");

        st.elegy_presets = vec![
            VehiclePresetEntry::venturas_blvd_fallback(),
            VehiclePresetEntry {
                preset_hash: 0x53AA_EDF4,
                item_hash: 0x6E01_1784,
                mod_count: 194,
                is_non_default: true,
            },
        ];
        assert_eq!(
            st.selected_preset().unwrap().preset_hash,
            PRESET_VENTURAS_BLVD_ELEGY
        );
        assert_eq!(st.preset_row_detail(), "1/2: Venturas BLVD (0xCBDEC502)");
        st.cycle_preset();
        assert_eq!(st.selected_preset().unwrap().preset_hash, 0x53AA_EDF4);
        st.cycle_preset();
        assert_eq!(st.selected_preset(), None);
        assert_eq!(st.preset_row_detail(), "Stock (no preset)");
        st.cycle_preset();
        assert_eq!(
            st.selected_preset().unwrap().preset_hash,
            PRESET_VENTURAS_BLVD_ELEGY
        );
    }
}
