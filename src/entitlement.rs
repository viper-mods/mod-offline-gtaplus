//! Native GTA VI `1.0.2.1` GTA+ offline entitlement bridge via Rockstar's own
//! `rlScMembership::SetMembershipInfo` event pipeline (zero code patches).
//!
//! How GTA VI `1.0.2.1` gates GTA+ rewards (*"Collect your Venturas BLVD Elegy"* `0x93812CA8`
//! after Chapter 3's *"Car Service"* `0x2A54BD24` + Caledonia Boulevard Garage):
//!
//! - `g_EntitlementMgr` (`RVA 0x99AA6B8`, resolver at `+0x20`) registers three providers:
//!   1. XStore Durable Provider (`vtable 0x146301060`), which hardcodes only `specialedition`
//!      (`0x69E0B8DF`) and `vicecitypack` (`0x2451F726`).
//!   2. Provider 2 (`vtable 0x1463010E0`, `0x2C25C211`).
//!   3. `GtaPlusProvider` (`vtable 0x1463010A0`, `Evaluate` = `RVA 0x19CF670`), which handles
//!      `0x24FBBFB7` (`joaat("gtaplus")`) by reading `g_MembershipTable` (`RVA 0x9890FA0`).
//! - Calling `rlScMembership::SetMembershipInfo` (`RVA 0x3DBB130`) under its recursive mutex
//!   (`RVA 0x98911E0`) updates the local gamer's `rlScMembershipInfo` slot and broadcasts
//!   `rlScMembershipEvent` (`RVA 0x3DBB6E0`) to `GtaPlusProvider::OnMembershipEvent`
//!   (`RVA 0x292AB90`), driving the game's full native entitlement cascade for `0x03DB484E`
//!   (`joaat("subscription")`) and UnlockMgr hash `0x01BAD7D5`.

use core::mem::{offset_of, size_of};

#[cfg(not(test))]
use viper::commands::Args;
#[cfg(not(test))]
use viper::Game;
#[cfg(not(test))]
use viper_rt::engine::plausible;
#[cfg(not(test))]
use viper_rt::link::game_addr;

/// Safe unaligned read from game memory backed by `viper_rt::sys::try_read_bytes`.
#[cfg(not(test))]
#[inline]
unsafe fn try_rd<T: Copy>(addr: usize) -> Option<T> {
    if addr < 0x10000 {
        return None;
    }
    let mut val = core::mem::MaybeUninit::<T>::zeroed();
    let dst = core::slice::from_raw_parts_mut(val.as_mut_ptr() as *mut u8, size_of::<T>());
    if viper_rt::sys::try_read_bytes(addr, dst) {
        Some(val.assume_init())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Verified GTA VI 1.0.2.1 RVAs (imagebase 0x140000000)
// ---------------------------------------------------------------------------

/// `void rlScMembership::SetMembershipInfo(Slot* slot, const RlScMembershipInfo* info, u32 source, const u32* state)`
pub const RVA_SET_MEMBERSHIP_INFO: u32 = 0x03DB_B130;
/// `void sysCritSec::Lock(void* cs)`
pub const RVA_CRITSEC_LOCK: u32 = 0x0000_4B40;
/// `void sysCritSec::Unlock(void* cs)`
pub const RVA_CRITSEC_UNLOCK: u32 = 0x04D9_DAB0;
/// `u32 GetLocalGamerIndex()`
pub const RVA_GET_LOCAL_GAMER_INDEX: u32 = 0x0526_8620;
/// `bool rlScMembership::HasMembership(u32 gamer, u32 sub_id)`
pub const RVA_HAS_MEMBERSHIP: u32 = 0x019C_F6B0;

/// `u8`: set to `1` once `g_MembershipTable` has been initialized (`0x1458934F5`).
pub const RVA_MEMBERSHIP_INIT_FLAG: u32 = 0x0989_0F90;
/// `rlScMembershipSlot[4]`, stride `0x88` bytes (`0x149890FA0`).
pub const RVA_MEMBERSHIP_TABLE: u32 = 0x0989_0FA0;
/// Recursive critical section guarding `g_MembershipTable` (`0x1498911E0`).
pub const RVA_MEMBERSHIP_MUTEX: u32 = 0x0989_11E0;
/// `CEntitlementManager*` global singleton pointer (`0x1499AA6B8`).
pub const RVA_ENTITLEMENT_MGR_PTR: u32 = 0x099A_A6B8;
/// `u32`: active local gamer slot (`0..=3`, read by `0x145268620`).
pub const RVA_LOCAL_GAMER_INDEX_VAR: u32 = 0x06C3_1B50;
/// `CStoreSubMgr*` pointer (`0x14AAD5E10`); `+0x2F8` bit 0 is read by `NETWORK::_GET_SUBSCRIPTION_STATUS`.
pub const RVA_STORE_SUB_MGR_PTR: u32 = 0x0AAD_5E10;
/// `u32`: entitlement feature bitmask (`0x14AB444F8`); bit 18 (`0x40000`) = GTA+ subscription.
pub const RVA_ENTITLEMENT_FLAGS_WORD: u32 = 0x0AB4_44F8;

/// Maximum valid gamer slot index (`0..=3`).
pub const MAX_GAMER_INDEX: u32 = 3;
/// Byte stride of each gamer entry in `g_MembershipTable` (`(idx << 7) + (idx * 8)` = `0x88`).
pub const MEMBERSHIP_SLOT_STRIDE: usize = 0x88;

/// Offsets inside each `0x88`-byte gamer slot of `g_MembershipTable`.
pub const SLOT_OFF_INFO: usize = 0x10;
pub const SLOT_OFF_IS_VALID: usize = 0x28;
#[allow(dead_code)]
pub const SLOT_OFF_SOURCE: usize = 0x2C;
pub const SLOT_OFF_STATE: usize = 0x30;

/// Offset of the active subscription bit in `*RVA_STORE_SUB_MGR_PTR` (`0x1440EC08D`).
pub const STORE_SUB_ACTIVE_OFF: usize = 0x2F8;
/// Bit 18 (`0x40000`) in `RVA_ENTITLEMENT_FLAGS_WORD` (`0x142F20291`).
pub const ENTITLEMENT_FLAG_SUBSCRIPTION_BIT: u32 = 1 << 18;

/// Ready/fetched membership state value expected by `0x145903020` / `0x1440EC4E2`.
pub const MEMBERSHIP_STATE_READY: u32 = 2;
/// Membership update source tag passed to `SetMembershipInfo`.
pub const MEMBERSHIP_SOURCE_LOCAL: u32 = 1;

// ---------------------------------------------------------------------------
// Verified GTA VI 1.0.2.1 native & content hashes
// ---------------------------------------------------------------------------

/// `(u32 content_hash) -> u8`: wraps `CheckEntitlementStatus(g_EntitlementMgr, &hash)` (`RVA 0x03CCDD30`).
pub const HASH_GET_ENTITLEMENT_STATE: u64 = 0x2C61_FA99_4B5D_7377;
/// `UNLOCK::UNLOCK_IS_UNLOCKED(u32 unlock_hash) -> bool` (`RVA 0x044CB870`).
pub const HASH_UNLOCK_IS_UNLOCKED: u64 = 0x49FB_F18A_3B49_9F38;
/// `NETWORK::_GET_SUBSCRIPTION_STATUS() -> u8` (`RVA 0x04C13D20`).
pub const HASH_GET_SUBSCRIPTION_STATUS: u64 = 0x895D_8AE7_D61C_50ED;

/// `joaat("subscription")` — top-level content hash gated by `0x24FBBFB7` (`gtaplus`).
pub const HASH_CONTENT_SUBSCRIPTION: u32 = 0x03DB_484E;
/// `joaat("gtaplus")` — entitlement hash evaluated by `GtaPlusProvider`.
#[allow(dead_code)]
pub const HASH_ENTITLEMENT_GTAPLUS: u32 = 0x24FB_BFB7;
/// `UnlockMgr` hash paired with `subscription` in `0x1415A7D80`.
pub const HASH_UNLOCK_SUBSCRIPTION: u32 = 0x01BA_D7D5;

/// Story flow node hashes for reference/diagnostics.
#[allow(dead_code)]
pub const STORY_NODE_CAR_SERVICE: u32 = 0x2A54_BD24;
#[allow(dead_code)]
pub const STORY_NODE_VENTURAS_ELEGY: u32 = 0x9381_2CA8;

// ---------------------------------------------------------------------------
// Verified 32-byte prologues from GTA VI 1.0.2.1 (`game_scarlett_master.exe`)
// ---------------------------------------------------------------------------

pub const PROLOGUE_SET_MEMBERSHIP_INFO: [u8; 32] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78, 0x80, 0x79, 0x28, 0x00,
    0x44, 0x8B, 0x35, 0x09, 0x5E, 0xAD, 0x05, 0x4C, 0x89, 0xCB, 0x44, 0x89, 0xC5, 0x48, 0x89, 0xD7,
];

pub const PROLOGUE_CRITSEC_LOCK: [u8; 32] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69, 0x1C, 0x48,
    0x8B, 0x19, 0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x48, 0x8B,
];

pub const PROLOGUE_CRITSEC_UNLOCK: [u8; 32] = [
    0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A, 0x49, 0xB8, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF,
    0xFF, 0xFF, 0x44, 0x8D, 0x48, 0xFF, 0x48, 0x89, 0xC2, 0x4D, 0x09, 0xC1, 0xF0, 0x4C, 0x0F, 0xB1,
];

pub const PROLOGUE_HAS_MEMBERSHIP: [u8; 32] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x1D, 0x22, 0x1B, 0xEC, 0x07, 0x89, 0xCF,
    0x89, 0xD6, 0x48, 0x89, 0xD9, 0xE8, 0x76, 0x54, 0x63, 0xFE, 0x89, 0xF9, 0x89, 0xF2, 0xE8, 0x1D,
];

/// `mov eax, [rip + 0x19C952A]; ret` (7 bytes before `int3` padding).
pub const PROLOGUE_GET_LOCAL_GAMER_INDEX: [u8; 7] = [0x8B, 0x05, 0x2A, 0x95, 0x9C, 0x01, 0xC3];

// ---------------------------------------------------------------------------
// Native engine struct
// ---------------------------------------------------------------------------

/// 24-byte `rlScMembershipInfo` struct passed to `rlScMembership::SetMembershipInfo`
/// (`RVA 0x3DBB130`) and stored at `g_MembershipTable[gamer] + 0x10`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RlScMembershipInfo {
    /// `+0x00`: `1` = active GTA+ membership, `0` = inactive.
    pub has_membership: u8,
    pub _pad: [u8; 7],
    /// `+0x08`: membership start POSIX timestamp.
    pub start_posix: u64,
    /// `+0x10`: membership expiry POSIX timestamp (`0` = never expires per `0x143DBB766`).
    pub expire_posix: u64,
}

impl RlScMembershipInfo {
    pub const fn active() -> Self {
        Self {
            has_membership: 1,
            _pad: [0; 7],
            start_posix: 1,
            expire_posix: 0,
        }
    }

    pub const fn inactive() -> Self {
        Self {
            has_membership: 0,
            _pad: [0; 7],
            start_posix: 0,
            expire_posix: 0,
        }
    }
}

const _: () = {
    assert!(size_of::<RlScMembershipInfo>() == 24);
    assert!(offset_of!(RlScMembershipInfo, has_membership) == 0x00);
    assert!(offset_of!(RlScMembershipInfo, start_posix) == 0x08);
    assert!(offset_of!(RlScMembershipInfo, expire_posix) == 0x10);
};

// ---------------------------------------------------------------------------
// Pure verification & state-transition helpers (unit-tested on host)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrologueMatch {
    /// All bytes match GTA VI `1.0.2.1` verbatim.
    Exact,
    /// Leading x64 detour (`E9`, `FF 25`, `48 B8 .. FF E0`, `49 BB .. 41 FF E3`, `68 .. C3`,
    /// or `EB`) detected, with the remaining tail bytes matching `1.0.2.1`.
    Hooked(usize),
    /// Bytes do not match `1.0.2.1`.
    Mismatch,
}

impl PrologueMatch {
    #[allow(dead_code)]
    #[inline]
    pub const fn is_ok(self) -> bool {
        !matches!(self, Self::Mismatch)
    }
}

/// Detects a standard x64 inline detour at byte 0 and returns its byte length, if present.
pub const fn detect_detour_len(live: &[u8]) -> Option<usize> {
    if live.len() >= 13
        && live[0] == 0x49
        && live[1] == 0xBB
        && live[10] == 0x41
        && live[11] == 0xFF
        && live[12] == 0xE3
    {
        // mov r11, imm64; jmp r11
        return Some(13);
    }
    if live.len() >= 12
        && live[0] == 0x48
        && live[1] == 0xB8
        && live[10] == 0xFF
        && live[11] == 0xE0
    {
        // mov rax, imm64; jmp rax
        return Some(12);
    }
    if live.len() >= 6 && live[0] == 0xFF && live[1] == 0x25 {
        // jmp qword ptr [rip + disp32] (6 bytes; may be followed by 8-byte inline target = 14 bytes)
        return Some(6);
    }
    if live.len() >= 6 && live[0] == 0x68 && live[5] == 0xC3 {
        // push imm32; ret
        return Some(6);
    }
    if live.len() >= 5 && live[0] == 0xE9 {
        // jmp rel32
        return Some(5);
    }
    if live.len() >= 2 && live[0] == 0xEB {
        // jmp rel8
        return Some(2);
    }
    None
}

/// Verifies `live` bytes against `expected`, tolerating common x64 inline detours (such as
/// LMB 0.9.1 / multi-mod hooks on `CritSecLock` `0x4B40`) as long as the unhooked tail bytes
/// match GTA VI `1.0.2.1`.
pub fn match_prologue_hook_tolerant(live: &[u8], expected: &[u8]) -> PrologueMatch {
    if live.len() < expected.len() || expected.is_empty() {
        return PrologueMatch::Mismatch;
    }
    let live = &live[..expected.len()];
    if live == expected {
        return PrologueMatch::Exact;
    }
    if let Some(skip) = detect_detour_len(live) {
        // For `FF 25 00 00 00 00 <8-byte addr>` (14-byte absolute jump), check tail at 14 as well.
        if skip == 6
            && live.len() >= 18
            && live[2..6] == [0, 0, 0, 0]
            && live[14..] == expected[14..]
        {
            return PrologueMatch::Hooked(14);
        }
        // Require at least 2 verified tail bytes (or >= 1 for 7-byte tiny functions) so random
        // code starting with E9/EB can never falsely match.
        let min_tail = if expected.len() <= 8 { 1 } else { 8 };
        if skip < expected.len()
            && expected.len() - skip >= min_tail
            && live[skip..] == expected[skip..]
        {
            return PrologueMatch::Hooked(skip);
        }
    }
    PrologueMatch::Mismatch
}

/// Computes the byte address of `g_MembershipTable[gamer_idx]`, returning `None` if `gamer_idx > 3`
/// or on overflow.
pub const fn membership_slot_addr(table_base: usize, gamer_idx: u32) -> Option<usize> {
    if gamer_idx > MAX_GAMER_INDEX {
        return None;
    }
    table_base.checked_add((gamer_idx as usize) * MEMBERSHIP_SLOT_STRIDE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyDecision {
    AlreadySet,
    Write(RlScMembershipInfo),
}

/// Pure decision helper: determines whether `SetMembershipInfo` needs to be called given the
/// desired toggle state, `force` flag, and current slot fields.
pub const fn decide_apply(
    desired_active: bool,
    force: bool,
    cur_has: u8,
    cur_valid: u8,
    cur_state: u32,
) -> ApplyDecision {
    if !force {
        if desired_active && cur_has == 1 && (cur_valid & 1) == 1 && cur_state == MEMBERSHIP_STATE_READY {
            return ApplyDecision::AlreadySet;
        }
        if !desired_active && cur_has == 0 && (cur_valid & 1) == 1 {
            return ApplyDecision::AlreadySet;
        }
    }
    if desired_active {
        ApplyDecision::Write(RlScMembershipInfo::active())
    } else {
        ApplyDecision::Write(RlScMembershipInfo::inactive())
    }
}

/// Human-readable label for `GET_ENTITLEMENT_STATE(Hash) -> u8` (`0x2C61FA994B5D7377`).
pub const fn entitlement_state_label(code: u8) -> &'static str {
    match code {
        0 => "UNKNOWN(0)",
        1 => "LOCKED(1)",
        2 => "UNINST(2)",
        3 => "PENDING(3)",
        4 => "ENTITLED(4)",
        5 => "MOUNTED(5)",
        _ => "OTHER",
    }
}

/// Human-readable label for `NETWORK::_GET_SUBSCRIPTION_STATUS() -> u8` (`0x895D8AE7D61C50ED`).
pub const fn sub_status_label(code: u8) -> &'static str {
    match code {
        0 => "NONE(0)",
        1 => "BUSY(1)",
        2 => "STALE(2)",
        3 => "ACTIVE(3)",
        _ => "OTHER",
    }
}

// ---------------------------------------------------------------------------
// Runtime verification, apply, and diagnostics (Windows game image)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildCheck {
    Unchecked,
    Verified { hooked_count: u8 },
    Mismatch { failed_site: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// `SetMembershipInfo` was invoked and broadcast the membership event.
    Applied { gamer: u32, active: bool },
    /// Slot was already in the desired state; no call needed.
    AlreadySet { gamer: u32, active: bool },
    /// `g_MembershipTable` or `g_EntitlementMgr` is not initialized yet.
    NotReady(&'static str),
    /// Build prologue mismatch; refused to call raw RVAs.
    BuildMismatch(&'static str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    pub build_ok: bool,
    pub hooked_prologues: u8,
    pub local_gamer: Option<u32>,
    pub table_initialized: bool,
    pub entitlement_mgr_ready: bool,
    pub has_membership: bool,
    pub is_valid: bool,
    pub mem_state: u32,
    pub entitlement_state_sub: Option<u8>,
    pub unlock_sub: Option<bool>,
    pub sub_status: Option<u8>,
    pub store_sub_active_bit: Option<bool>,
    pub flags_bit18: bool,
}

#[cfg(not(test))]
fn verify_site(rva: u32, expected: &[u8]) -> PrologueMatch {
    let addr = game_addr(rva);
    let mut buf = [0u8; 32];
    let n = expected.len().min(buf.len());
    // SAFETY: `try_rd` / `try_read_bytes` safely guards reads against faults.
    if !unsafe { viper_rt::sys::try_read_bytes(addr, &mut buf[..n]) } {
        return PrologueMatch::Mismatch;
    }
    match_prologue_hook_tolerant(&buf[..n], expected)
}

#[cfg(not(test))]
pub fn check_build(cache: &mut BuildCheck) -> BuildCheck {
    if !matches!(*cache, BuildCheck::Unchecked) {
        return *cache;
    }
    let sites: [(&'static str, u32, &[u8]); 5] = [
        ("SetMembershipInfo", RVA_SET_MEMBERSHIP_INFO, &PROLOGUE_SET_MEMBERSHIP_INFO),
        ("CritSecLock", RVA_CRITSEC_LOCK, &PROLOGUE_CRITSEC_LOCK),
        ("CritSecUnlock", RVA_CRITSEC_UNLOCK, &PROLOGUE_CRITSEC_UNLOCK),
        ("HasMembership", RVA_HAS_MEMBERSHIP, &PROLOGUE_HAS_MEMBERSHIP),
        ("GetLocalGamerIndex", RVA_GET_LOCAL_GAMER_INDEX, &PROLOGUE_GET_LOCAL_GAMER_INDEX),
    ];
    let mut hooked_count = 0u8;
    for (name, rva, expected) in sites {
        match verify_site(rva, expected) {
            PrologueMatch::Exact => {}
            PrologueMatch::Hooked(len) => {
                hooked_count = hooked_count.saturating_add(1);
                viper::log!("offline_gtaplus: {name} (RVA 0x{rva:X}) has {len}-byte detour, tail verified");
            }
            PrologueMatch::Mismatch => {
                viper::log!("offline_gtaplus: prologue mismatch at {name} (RVA 0x{rva:X}); disabling");
                *cache = BuildCheck::Mismatch { failed_site: name };
                return *cache;
            }
        }
    }
    *cache = BuildCheck::Verified { hooked_count };
    *cache
}

#[cfg(not(test))]
pub fn apply_membership(cache: &mut BuildCheck, active: bool, force: bool) -> ApplyOutcome {
    match check_build(cache) {
        BuildCheck::Verified { .. } => {}
        BuildCheck::Mismatch { failed_site } => return ApplyOutcome::BuildMismatch(failed_site),
        BuildCheck::Unchecked => return ApplyOutcome::BuildMismatch("unchecked"),
    }

    // SAFETY: `try_rd` guards every read through the VEH/VirtualQuery memory guard.
    let init_flag = unsafe { try_rd::<u8>(game_addr(RVA_MEMBERSHIP_INIT_FLAG)) }.unwrap_or(0);
    if init_flag != 1 {
        return ApplyOutcome::NotReady("membership table not initialized");
    }
    let ent_mgr = unsafe { try_rd::<usize>(game_addr(RVA_ENTITLEMENT_MGR_PTR)) }.unwrap_or(0);
    if !plausible(ent_mgr) {
        return ApplyOutcome::NotReady("entitlement manager not ready");
    }
    let gamer = match unsafe { try_rd::<u32>(game_addr(RVA_LOCAL_GAMER_INDEX_VAR)) } {
        Some(g) if g <= MAX_GAMER_INDEX => g,
        _ => return ApplyOutcome::NotReady("local gamer not signed in"),
    };
    let Some(slot_addr) = membership_slot_addr(game_addr(RVA_MEMBERSHIP_TABLE), gamer) else {
        return ApplyOutcome::NotReady("invalid slot address");
    };

    let cur_has = unsafe { try_rd::<u8>(slot_addr + SLOT_OFF_INFO) }.unwrap_or(0);
    let cur_valid = unsafe { try_rd::<u8>(slot_addr + SLOT_OFF_IS_VALID) }.unwrap_or(0);
    let cur_state = unsafe { try_rd::<u32>(slot_addr + SLOT_OFF_STATE) }.unwrap_or(0);

    let info = match decide_apply(active, force, cur_has, cur_valid, cur_state) {
        ApplyDecision::AlreadySet => return ApplyOutcome::AlreadySet { gamer, active },
        ApplyDecision::Write(info) => info,
    };

    let mutex_addr = game_addr(RVA_MEMBERSHIP_MUTEX);
    let state: u32 = MEMBERSHIP_STATE_READY;

    // SAFETY:
    // - All 5 prologues were verified (hook-tolerant) for GTA VI 1.0.2.1 above.
    // - `g_MembershipTable` init flag is 1 and `g_EntitlementMgr` is a plausible live pointer.
    // - `mutex_addr` is the exact recursive critical section held by `0x143DBA940` around
    //   `SetMembershipInfo` (`0x143DBB130`).
    // - Runs on VIper's game hook thread.
    unsafe {
        let lock_fn: extern "C" fn(usize) = core::mem::transmute(game_addr(RVA_CRITSEC_LOCK));
        let unlock_fn: extern "C" fn(usize) = core::mem::transmute(game_addr(RVA_CRITSEC_UNLOCK));
        let set_info_fn: extern "C" fn(usize, *const RlScMembershipInfo, u32, *const u32) =
            core::mem::transmute(game_addr(RVA_SET_MEMBERSHIP_INFO));

        lock_fn(mutex_addr);
        set_info_fn(slot_addr, &info, MEMBERSHIP_SOURCE_LOCAL, &state);
        unlock_fn(mutex_addr);
    }

    ApplyOutcome::Applied { gamer, active }
}

#[cfg(not(test))]
pub fn read_diagnostics(g: &Game<'_>, cache: &mut BuildCheck) -> Diagnostics {
    let check = check_build(cache);
    let (build_ok, hooked_prologues) = match check {
        BuildCheck::Verified { hooked_count } => (true, hooked_count),
        _ => (false, 0),
    };

    let mut d = Diagnostics {
        build_ok,
        hooked_prologues,
        ..Diagnostics::default()
    };

    // SAFETY: guarded reads via `try_rd` + `plausible`.
    unsafe {
        d.table_initialized = try_rd::<u8>(game_addr(RVA_MEMBERSHIP_INIT_FLAG)).unwrap_or(0) == 1;
        let ent_mgr = try_rd::<usize>(game_addr(RVA_ENTITLEMENT_MGR_PTR)).unwrap_or(0);
        d.entitlement_mgr_ready = plausible(ent_mgr);

        if let Some(gamer) = try_rd::<u32>(game_addr(RVA_LOCAL_GAMER_INDEX_VAR)) {
            if gamer <= MAX_GAMER_INDEX {
                d.local_gamer = Some(gamer);
                if let Some(slot) = membership_slot_addr(game_addr(RVA_MEMBERSHIP_TABLE), gamer) {
                    d.has_membership = try_rd::<u8>(slot + SLOT_OFF_INFO).unwrap_or(0) != 0;
                    d.is_valid = (try_rd::<u8>(slot + SLOT_OFF_IS_VALID).unwrap_or(0) & 1) != 0;
                    d.mem_state = try_rd::<u32>(slot + SLOT_OFF_STATE).unwrap_or(0);
                }
            }
        }

        let store_mgr = try_rd::<usize>(game_addr(RVA_STORE_SUB_MGR_PTR)).unwrap_or(0);
        if plausible(store_mgr) {
            d.store_sub_active_bit = try_rd::<u8>(store_mgr + STORE_SUB_ACTIVE_OFF)
                .map(|b| (b & 1) != 0);
        }

        let flags_word = try_rd::<u32>(game_addr(RVA_ENTITLEMENT_FLAGS_WORD)).unwrap_or(0);
        d.flags_bit18 = (flags_word & ENTITLEMENT_FLAG_SUBSCRIPTION_BIT) != 0;

        // Native reads via VIper's verified hash resolver.
        let mut a_sub = Args::new();
        a_sub.u32(HASH_CONTENT_SUBSCRIPTION);
        d.entitlement_state_sub = g
            .call_by_hash(HASH_GET_ENTITLEMENT_STATE, &a_sub, 1)
            .map(|r| r.u32() as u8);

        let mut a_unl = Args::new();
        a_unl.u32(HASH_UNLOCK_SUBSCRIPTION);
        d.unlock_sub = g
            .call_by_hash(HASH_UNLOCK_IS_UNLOCKED, &a_unl, 1)
            .map(|r| r.bool());

        d.sub_status = g
            .call_by_hash(HASH_GET_SUBSCRIPTION_STATUS, &Args::new(), 1)
            .map(|r| r.u32() as u8);
    }

    d
}

// ---------------------------------------------------------------------------
// Host unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_info_layout_matches_engine() {
        assert_eq!(size_of::<RlScMembershipInfo>(), 24);
        assert_eq!(offset_of!(RlScMembershipInfo, has_membership), 0x00);
        assert_eq!(offset_of!(RlScMembershipInfo, start_posix), 0x08);
        assert_eq!(offset_of!(RlScMembershipInfo, expire_posix), 0x10);

        let on = RlScMembershipInfo::active();
        assert_eq!(on.has_membership, 1);
        assert_eq!(on.start_posix, 1);
        assert_eq!(on.expire_posix, 0);

        let off = RlScMembershipInfo::inactive();
        assert_eq!(off.has_membership, 0);
        assert_eq!(off.start_posix, 0);
        assert_eq!(off.expire_posix, 0);
    }

    #[test]
    fn slot_address_math_matches_shift_and_add() {
        let base = 0x14989_0FA0usize;
        assert_eq!(membership_slot_addr(base, 0), Some(0x14989_0FA0));
        assert_eq!(membership_slot_addr(base, 1), Some(0x14989_1028));
        assert_eq!(membership_slot_addr(base, 2), Some(0x14989_10B0));
        assert_eq!(membership_slot_addr(base, 3), Some(0x14989_1138));
        assert_eq!(membership_slot_addr(base, 4), None);
        assert_eq!(membership_slot_addr(base, u32::MAX), None);
        assert_eq!(membership_slot_addr(usize::MAX - 0x10, 1), None);
    }

    #[test]
    fn prologue_matching_exact_and_hook_tolerant() {
        // Exact match
        let exact = match_prologue_hook_tolerant(&PROLOGUE_CRITSEC_LOCK, &PROLOGUE_CRITSEC_LOCK);
        assert_eq!(exact, PrologueMatch::Exact);
        assert!(exact.is_ok());

        // E9 rel32 (5-byte jump detour, e.g. LMB / MinHook)
        let mut e9 = PROLOGUE_CRITSEC_LOCK;
        e9[0] = 0xE9;
        e9[1..5].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        assert_eq!(
            match_prologue_hook_tolerant(&e9, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(5)
        );

        // FF 25 rel32 (6-byte indirect jump detour)
        let mut ff25 = PROLOGUE_CRITSEC_LOCK;
        ff25[0..6].copy_from_slice(&[0xFF, 0x25, 0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(
            match_prologue_hook_tolerant(&ff25, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(6)
        );

        // FF 25 00 00 00 00 <8-byte addr> (14-byte absolute jump detour)
        let mut ff25_abs = PROLOGUE_SET_MEMBERSHIP_INFO;
        ff25_abs[0..6].copy_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
        ff25_abs[6..14].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
        assert_eq!(
            match_prologue_hook_tolerant(&ff25_abs, &PROLOGUE_SET_MEMBERSHIP_INFO),
            PrologueMatch::Hooked(14)
        );

        // 48 B8 imm64 FF E0 (12-byte mov rax + jmp rax)
        let mut mov_jmp = PROLOGUE_CRITSEC_UNLOCK;
        mov_jmp[0..2].copy_from_slice(&[0x48, 0xB8]);
        mov_jmp[2..10].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04]);
        mov_jmp[10..12].copy_from_slice(&[0xFF, 0xE0]);
        assert_eq!(
            match_prologue_hook_tolerant(&mov_jmp, &PROLOGUE_CRITSEC_UNLOCK),
            PrologueMatch::Hooked(12)
        );

        // Wrong tail even with E9 must be rejected (different game build)
        let mut bad_tail = e9;
        bad_tail[20] ^= 0xFF;
        let bad_tail_res = match_prologue_hook_tolerant(&bad_tail, &PROLOGUE_CRITSEC_LOCK);
        assert_eq!(bad_tail_res, PrologueMatch::Mismatch);
        assert!(!bad_tail_res.is_ok());

        // Random bytes without detour rejected
        let mut bad = PROLOGUE_CRITSEC_LOCK;
        bad[0] = 0x90;
        assert_eq!(
            match_prologue_hook_tolerant(&bad, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Mismatch
        );

        // Short 7-byte GetLocalGamerIndex exact + E9 hooked
        assert_eq!(
            match_prologue_hook_tolerant(&PROLOGUE_GET_LOCAL_GAMER_INDEX, &PROLOGUE_GET_LOCAL_GAMER_INDEX),
            PrologueMatch::Exact
        );
        let mut short_e9 = PROLOGUE_GET_LOCAL_GAMER_INDEX;
        short_e9[0..5].copy_from_slice(&[0xE9, 0x01, 0x02, 0x03, 0x04]);
        assert_eq!(
            match_prologue_hook_tolerant(&short_e9, &PROLOGUE_GET_LOCAL_GAMER_INDEX),
            PrologueMatch::Hooked(5)
        );
    }

    #[test]
    fn state_transitions_avoid_redundant_writes() {
        // Uninitialized slot -> apply ON writes active info
        assert_eq!(
            decide_apply(true, false, 0, 0, 0),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Already active + valid + ready -> no-op on 1 Hz poll
        assert_eq!(
            decide_apply(true, false, 1, 1, MEMBERSHIP_STATE_READY),
            ApplyDecision::AlreadySet
        );
        // Force re-apply writes even when already set
        assert_eq!(
            decide_apply(true, true, 1, 1, MEMBERSHIP_STATE_READY),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Valid bit missing -> re-apply writes
        assert_eq!(
            decide_apply(true, false, 1, 0, MEMBERSHIP_STATE_READY),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // State not READY (e.g. reset to 0) -> re-apply writes
        assert_eq!(
            decide_apply(true, false, 1, 1, 0),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Toggle OFF from active -> writes inactive info
        assert_eq!(
            decide_apply(false, false, 1, 1, MEMBERSHIP_STATE_READY),
            ApplyDecision::Write(RlScMembershipInfo::inactive())
        );
        // Already inactive + valid -> no-op
        assert_eq!(
            decide_apply(false, false, 0, 1, MEMBERSHIP_STATE_READY),
            ApplyDecision::AlreadySet
        );
    }
}
