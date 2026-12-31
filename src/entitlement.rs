//! Native GTA VI `1.0.2.1` GTA+ offline entitlement bridge via Rockstar's own
//! `rlScMembership::SetMembershipInfo` event pipeline (zero code patches), plus live
//! `CVehiclePresetManager` preset discovery and safe async full-ECS spawning for the
//! Venturas BLVD Elegy (`0xCBDEC502`).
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
//! - Standout / custom vehicle presets (including the Venturas BLVD Elegy `0xCBDEC502` on
//!   `'90 Annis Elegy` `0xD3A19CECE719C563`) are registered in `g_VehPresetMgr`
//!   (`RVA 0x0A922F18`, compact heap base `RVA 0x0AB83EC0`) and applied via
//!   `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH` (`0x6641A3E95C5A9BCF`) — which requires a
//!   full vehicle with ECS customization component `0x1E` (`RVA 0x04E68150`) created via
//!   RAGE9's async `VehicleCreate_AsyncRequest` (`RVA 0x007920B0`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::mem::{offset_of, size_of};

#[cfg(not(test))]
use alloc::boxed::Box;
#[cfg(not(test))]
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
#[cfg(not(test))]
use viper::commands::Args;
#[cfg(not(test))]
use viper::{Game, Vec3};
#[cfg(not(test))]
use viper_rt::engine::{self, plausible};
#[cfg(not(test))]
use viper_rt::layout::game as layout;
#[cfg(not(test))]
use viper_rt::layout::game::vehicle_params as vp;
#[cfg(not(test))]
use viper_rt::link::game_addr;
#[cfg(not(test))]
use viper_rt::math;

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
// Verified GTA VI 1.0.2.1 RVAs (imagebase 0x140000000, timestamp 0x6AF783D4)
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
/// `bool CVehiclePresetManager::ApplyPreset(CVehicle* veh, u32 flags, u32 preset_hash, void* overrides)`
pub const RVA_APPLY_VEH_PRESET: u32 = 0x0381_5BE0;
/// `i32 VehicleCreate_AsyncRequest(Functor* created, Functor* failed, VehicleParams* p, Functor* extra)`
pub const RVA_VEHICLE_CREATE_REQUEST: u32 = 0x0079_20B0;
/// No-op callback stub passed in unused `VehicleCreate_AsyncRequest` functors.
#[cfg(not(test))]
pub const RVA_NULLSUB: u32 = 0x0000_4380;
/// `void* GetVehicleModComponent(u32 ecs_entity_id)`: returns NULL if ECS component `0x1E`
/// is not attached (which would crash `ApplyPreset` at `RVA 0x3815DCB`).
pub const RVA_ECS_GET_MOD_COMP: u32 = 0x04E6_8150;

/// Offset of `m_ecEntityId` (`u32`) inside `CVehicle` (`0x143815DBD: mov ecx, [rdi + 0x9c]`).
pub const VEHICLE_OFF_ECS_ID: usize = 0x9C;
/// Valid ECS pool type mask & expected tag checked at `0x144E68152..0x144E68157`.
pub const ECS_POOL_MASK: u32 = 0x003E_0000;
pub const ECS_POOL_VEHICLE_TAG: u32 = 0x0004_0000;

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

/// `CVehiclePresetCollection*` global singleton (`0x14A922F18`, read at `0x143815BF0`).
pub const RVA_VEH_PRESET_MGR_PTR: u32 = 0x0A92_2F18;
/// Compact 32-bit relative-offset heap base (`0x14AB83EC0`, read at `0x143815C2F`).
pub const RVA_COMPACT_HEAP_BASE_PTR: u32 = 0x0AB8_3EC0;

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

/// Offsets inside `CVehiclePresetCollection` and `CVehiclePreset` (verified at `0x143815C13..0x143815EE7`).
pub const PRESET_COLL_OFF_COUNT: usize = 0x14;
pub const PRESET_COLL_OFF_ARRAY: usize = 0x18;
pub const PRESET_ENTRY_OFF_DATA: usize = 0x10;
pub const PRESET_ENTRY_OFF_VALID: usize = 0x19;
pub const PRESET_ENTRY_OFF_HASH: usize = 0x20;
pub const PRESET_ENTRY_OFF_MODEL_MM3: usize = 0x28;
pub const PRESET_DATA_OFF_ITEM_HASH: usize = 0x10;
/// `0x1403744E0` returns `data + 0x20`; `*(u32*)(rax + 4)` = `data + 0x24` is the preset mod count.
pub const PRESET_DATA_OFF_MOD_COUNT: usize = 0x24;
/// `0x143815B34 -> 0x140005970`: `(byte[data + 0x80] & 1) == 0` marks the stock default preset;
/// `1` marks non-default custom / Standout / GTA+ presets.
pub const PRESET_DATA_OFF_FLAGS: usize = 0x80;

/// Hard upper bound when iterating `CVehiclePresetCollection` to prevent runaway reads.
pub const MAX_PRESET_SCAN: usize = 16_384;

/// Offset of the active subscription bit in `*RVA_STORE_SUB_MGR_PTR` (`0x1440EC08D`).
pub const STORE_SUB_ACTIVE_OFF: usize = 0x2F8;
/// Bit 15..18 in `RVA_ENTITLEMENT_FLAGS_WORD` (`0x142F20220..0x142F20296`):
/// - Bit 15 (`0x08000`): Special Edition (`0x69E0B8DF` / UnlockMgr `0xB8B5876A`)
/// - Bit 16 (`0x10000`): Vice City Pack (`0x2451F726` / UnlockMgr `0x8AFA2756`, `'55 Vapid`)
/// - Bit 17 (`0x20000`): Pre-Order (`0xBBA188D6` / UnlockMgr `0x1449AEF2`)
/// - Bit 18 (`0x40000`): GTA+ Subscription (`0x03DB484E` / UnlockMgr `0x01BAD7D5`)
pub const ENTITLEMENT_FLAG_SPEC_ED_BIT: u32 = 1 << 15;
pub const ENTITLEMENT_FLAG_VC_PACK_BIT: u32 = 1 << 16;
pub const ENTITLEMENT_FLAG_PREORDER_BIT: u32 = 1 << 17;
pub const ENTITLEMENT_FLAG_SUBSCRIPTION_BIT: u32 = 1 << 18;

/// Ready/fetched membership state value expected by `0x145903020` / `0x1440EC4E2`.
pub const MEMBERSHIP_STATE_READY: u32 = 2;
/// Membership update source tag passed to `SetMembershipInfo`.
pub const MEMBERSHIP_SOURCE_LOCAL: u32 = 1;

// ---------------------------------------------------------------------------
// Verified GTA VI 1.0.2.1 native, model, preset & content hashes
// ---------------------------------------------------------------------------

/// `(u32 content_hash) -> u8`: wraps `CheckEntitlementStatus(g_EntitlementMgr, &hash)` (`RVA 0x03CCDD30`).
pub const HASH_GET_ENTITLEMENT_STATE: u64 = 0x2C61_FA99_4B5D_7377;
/// `UNLOCK::UNLOCK_IS_UNLOCKED(u32 unlock_hash) -> bool` (`RVA 0x044CB870`).
pub const HASH_UNLOCK_IS_UNLOCKED: u64 = 0x49FB_F18A_3B49_9F38;
/// `NETWORK::_GET_SUBSCRIPTION_STATUS() -> u8` (`RVA 0x04C13D20`).
pub const HASH_GET_SUBSCRIPTION_STATUS: u64 = 0x895D_8AE7_D61C_50ED;
/// `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH(Vehicle veh, Hash preset)` (`RVA 0x04A7E950`).
pub const HASH_APPLY_VEHICLE_PRESET_BY_HASH: u64 = 0x6641_A3E9_5C5A_9BCF;

/// Verified GTA VI `1.0.2.1` archetype MurmurHash3-64 for `'90 Annis Elegy` (`elegy`).
pub const MODEL_ELEGY_HASH: u64 = 0xD3A1_9CEC_E719_C563;

/// Exact Venturas BLVD Elegy `CVehiclePreset` hash (`0xCBDEC502`, 187 mods, `item=0x6E011784`),
/// cross-verified from Caledonia Boulevard Garage script data (`(-673.17, 1382.73, 2.37)`)
/// and live `g_VehPresetMgr` enumeration.
pub const PRESET_VENTURAS_BLVD_ELEGY: u32 = 0xCBDE_C502;

/// `joaat("subscription")` — top-level content hash gated by `0x24FBBFB7` (`gtaplus`).
pub const HASH_CONTENT_SUBSCRIPTION: u32 = 0x03DB_484E;
/// `joaat("gtaplus")` — entitlement hash evaluated by `GtaPlusProvider`.
#[allow(dead_code)]
pub const HASH_ENTITLEMENT_GTAPLUS: u32 = 0x24FB_BFB7;
/// `UnlockMgr` hash paired with `subscription` in `0x1415A7D80`.
pub const HASH_UNLOCK_SUBSCRIPTION: u32 = 0x01BA_D7D5;
/// Companion `UnlockMgr` hash checked alongside `0x01BAD7D5` in `0x140101289`.
pub const HASH_UNLOCK_SUBSCRIPTION_ALT: u32 = 0x4746_FC61;

/// Story flow node hashes for reference/diagnostics.
#[allow(dead_code)]
pub const STORY_NODE_CAR_SERVICE: u32 = 0x2A54_BD24;
#[allow(dead_code)]
pub const STORY_NODE_VENTURAS_ELEGY: u32 = 0x9381_2CA8;

// ---------------------------------------------------------------------------
// Verified prologues from GTA VI 1.0.2.1 (`game_scarlett_master.exe`)
// ---------------------------------------------------------------------------

/// 9-byte Xbox Scarlett `mov rax, qword ptr gs:[0x58]` TLS load that VODKA/LARP rewrites
/// in-place to `call rel32; nop dword ptr [rax]` (`E8 xx xx xx xx 0F 1F 40 00`).
const XBOX_GS_TLS_LOAD: [u8; 9] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00];

pub const PROLOGUE_SET_MEMBERSHIP_INFO: [u8; 32] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78, 0x80, 0x79, 0x28, 0x00,
    0x44, 0x8B, 0x35, 0x09, 0x5E, 0xAD, 0x05, 0x4C, 0x89, 0xCB, 0x44, 0x89, 0xC5, 0x48, 0x89, 0xD7,
];

/// 48-byte prologue for `sysCritSec::Lock` (`RVA 0x0000_4B40`).
/// Bytes `18..27` are `mov rax, gs:[0x58]` (rewritten in-place by VODKA/LARP to `call rel32; nop4`).
pub const PROLOGUE_CRITSEC_LOCK: [u8; 48] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69, 0x1C, 0x48,
    0x8B, 0x19, 0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCE, 0x48, 0x8B,
    0x00, 0x8B, 0xB8, 0x54, 0x14, 0x00, 0x00, 0x83, 0xFF, 0xFF, 0x0F, 0x84, 0x83, 0x00, 0x00, 0x00,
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

/// 32-byte prologue for `CVehiclePresetManager::ApplyPreset` (`RVA 0x0381_5BE0`),
/// verifying the exact `mov rbp, [rip + 0x710D321]` (`RVA 0x0A92_2F18`) instruction.
pub const PROLOGUE_APPLY_VEH_PRESET: [u8; 32] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78,
    0x48, 0x8B, 0x2D, 0x21, 0xD3, 0x10, 0x07, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xCE, 0x89, 0xD3, 0x48,
];

/// 32-byte prologue for `VehicleCreate_AsyncRequest` (`RVA 0x0079_20B0`).
pub const PROLOGUE_VEHICLE_CREATE_REQUEST: [u8; 32] = [
    0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0xC4, 0xC1, 0x7C, 0x10, 0x01, 0x4C, 0x8D, 0x4C, 0x24,
    0x60, 0xC4, 0xC1, 0x7C, 0x11, 0x01, 0xC5, 0xFC, 0x10, 0x02, 0x48, 0x8D, 0x54, 0x24, 0x40, 0xC5,
];

/// 32-byte prologue for `GetVehicleModComponent` (`RVA 0x04E6_8150`, ECS component `0x1E`).
pub const PROLOGUE_ECS_GET_MOD_COMP: [u8; 32] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x04, 0x00, 0x75, 0x3A, 0x81, 0xE1,
    0xFF, 0xFF, 0x01, 0x00, 0x0F, 0xAF, 0x0D, 0x79, 0x5E, 0xD5, 0x05, 0x48, 0x8B, 0x05, 0x7E, 0x5E,
];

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
// Discovered Vehicle Preset record & pure ranking logic
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehiclePresetEntry {
    pub preset_hash: u32,
    pub item_hash: u32,
    pub mod_count: u32,
    /// `true` when `(byte[data + 0x80] & 1) != 0` (custom / Standout / GTA+ preset).
    pub is_non_default: bool,
}

impl VehiclePresetEntry {
    pub const fn venturas_blvd_fallback() -> Self {
        Self {
            preset_hash: PRESET_VENTURAS_BLVD_ELEGY,
            item_hash: 0x6E01_1784,
            mod_count: 187,
            is_non_default: true,
        }
    }
}

/// Deduplicates and ranks `'90 Annis Elegy` presets so the verified **Venturas BLVD Elegy**
/// (`0xCBDEC502`) is always pinned at index `0`, followed by remaining custom presets sorted
/// by highest `mod_count`, then stock presets.
pub fn rank_elegy_presets(presets: &mut Vec<VehiclePresetEntry>) {
    presets.sort_by(|a, b| {
        let a_venturas = a.preset_hash == PRESET_VENTURAS_BLVD_ELEGY;
        let b_venturas = b.preset_hash == PRESET_VENTURAS_BLVD_ELEGY;
        b_venturas
            .cmp(&a_venturas)
            .then_with(|| b.is_non_default.cmp(&a.is_non_default))
            .then_with(|| b.mod_count.cmp(&a.mod_count))
            .then_with(|| a.preset_hash.cmp(&b.preset_hash))
    });
    let mut i = 0;
    while i < presets.len() {
        let h = presets[i].preset_hash;
        let mut j = i + 1;
        while j < presets.len() {
            if presets[j].preset_hash == h {
                presets.remove(j);
            } else {
                j += 1;
            }
        }
        i += 1;
    }
}

/// Returns `true` if `ecs_entity_id` has the valid vehicle ECS pool tag (`0x40000`) checked
/// at `0x144E68152..0x144E68157`.
#[inline]
pub const fn is_valid_vehicle_ecs_id(ecs_entity_id: u32) -> bool {
    (ecs_entity_id & ECS_POOL_MASK) == ECS_POOL_VEHICLE_TAG
}

// ---------------------------------------------------------------------------
// Pure verification & state-transition helpers (unit-tested on host)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrologueMatch {
    /// All bytes match GTA VI `1.0.2.1` verbatim (or with standard VODKA/LARP in-place
    /// `gs:[0x58]` -> `CALL rel32 + NOP` TLS rewrite).
    Exact,
    /// Leading x64 detour (`E9`, `FF 25`, `48 FF 25`, `48 B8 .. FF E0`, `49 BB .. 41 FF E3`,
    /// `49 BA .. 41 FF E2`, `68 .. C3`, `50 48 B8 ..`, or `EB`) + optional `0xCC`/`0x90`
    /// padding detected, with the remaining tail bytes matching `1.0.2.1`.
    Hooked(usize),
    /// Bytes do not match `1.0.2.1`.
    Mismatch,
}

impl PrologueMatch {
    #[inline]
    pub const fn is_ok(self) -> bool {
        !matches!(self, Self::Mismatch)
    }
}

/// Returns `true` if a 9-byte `live` slice is a valid runtime TLS rewrite of Xbox Scarlett's
/// 9-byte `mov rax, qword ptr gs:[0x58]` (`65 48 8B 04 25 58 00 00 00`):
/// - `E8 <rel32> 0F 1F 40 00` (VODKA / LARP: `call rel32; nop dword ptr [rax]`)
/// - `E8 <rel32> 90 90 90 90` (`call rel32; 4x nop`)
/// - `E8 <rel32> 66 90 66 90` (`call rel32; 2x nop2`)
/// - `E8 <rel32> 66 0F 1F 00` (`call rel32; nop4`)
/// - `FF 15 <disp32> 90 90 90` (`call [rip+disp32]; 3x nop`)
/// - `FF 15 <disp32> 0F 1F 00` (`call [rip+disp32]; nop3`)
fn is_valid_tls_rewrite(live9: &[u8]) -> bool {
    if live9.len() != 9 {
        return false;
    }
    if live9[0] == 0xE8 {
        let pad = &live9[5..9];
        return pad == [0x0F, 0x1F, 0x40, 0x00]
            || pad == [0x90, 0x90, 0x90, 0x90]
            || pad == [0x66, 0x90, 0x66, 0x90]
            || pad == [0x66, 0x0F, 0x1F, 0x00];
    }
    if live9[0] == 0xFF && live9[1] == 0x15 {
        let pad = &live9[6..9];
        return pad == [0x90, 0x90, 0x90] || pad == [0x0F, 0x1F, 0x00];
    }
    false
}

/// Compares `live[start..]` against `expected[start..]`, treating any 9-byte `XBOX_GS_TLS_LOAD`
/// (`65 48 8B 04 25 58 00 00 00`) in `expected` as equivalent to a valid VODKA/LARP in-place
/// `CALL rel32 + NOP` TLS rewrite in `live`.
fn slice_matches_with_tls_rewrites(live: &[u8], expected: &[u8], start: usize) -> bool {
    if live.len() != expected.len() || start > expected.len() {
        return false;
    }
    let mut i = start;
    while i < expected.len() {
        if i + 9 <= expected.len() && expected[i..i + 9] == XBOX_GS_TLS_LOAD {
            if live[i..i + 9] == XBOX_GS_TLS_LOAD || is_valid_tls_rewrite(&live[i..i + 9]) {
                i += 9;
                continue;
            }
            return false;
        }
        if live[i] != expected[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Skips `0xCC` (`INT3`), `0x90` (`NOP`), and `66 90` (2-byte NOP) instruction-alignment
/// padding written by MinHook / SafetyHook / Detours / LMB after an inline detour.
fn skip_hook_padding(live: &[u8], start: usize, max_end: usize) -> usize {
    let limit = live.len().min(max_end);
    let mut k = start;
    while k < limit {
        if matches!(live[k], 0xCC | 0x90) {
            k += 1;
        } else if k + 1 < limit && live[k] == 0x66 && live[k + 1] == 0x90 {
            k += 2;
        } else {
            break;
        }
    }
    k
}

/// Returns candidate byte lengths for standard x64 inline detours at byte 0.
/// Ordered tightest-first so 6B `FF 25` is checked before 14B `FF 25 + abs64`.
fn detect_detour_candidates(live: &[u8]) -> ([usize; 2], usize) {
    let mut out = [0usize; 2];
    let mut n = 0usize;

    if live.len() >= 16
        && live[0] == 0x50
        && live[1] == 0x48
        && live[2] == 0xB8
        && live[11] == 0x48
        && live[12] == 0x87
        && live[13] == 0x04
        && live[14] == 0x24
        && live[15] == 0xC3
    {
        // push rax; mov rax, imm64; xchg [rsp], rax; ret
        out[n] = 16;
        n += 1;
    } else if live.len() >= 14
        && live[0] == 0x68
        && live[5] == 0xC7
        && live[6] == 0x44
        && live[7] == 0x24
        && live[8] == 0x04
        && live[13] == 0xC3
    {
        // push lo32; mov dword ptr [rsp+4], hi32; ret
        out[n] = 14;
        n += 1;
    } else if live.len() >= 13
        && live[0] == 0x49
        && live[1] == 0xBB
        && live[10] == 0x41
        && live[11] == 0xFF
        && live[12] == 0xE3
    {
        // mov r11, imm64; jmp r11
        out[n] = 13;
        n += 1;
    } else if live.len() >= 13
        && live[0] == 0x49
        && live[1] == 0xBA
        && live[10] == 0x41
        && live[11] == 0xFF
        && live[12] == 0xE2
    {
        // mov r10, imm64; jmp r10
        out[n] = 13;
        n += 1;
    } else if live.len() >= 12
        && live[0] == 0x48
        && live[1] == 0xB8
        && live[10] == 0xFF
        && live[11] == 0xE0
    {
        // mov rax, imm64; jmp rax
        out[n] = 12;
        n += 1;
    } else if live.len() >= 7 && live[0] == 0x48 && live[1] == 0xFF && live[2] == 0x25 {
        // REX.W jmp qword ptr [rip + disp32] (7B first, then 15B with inline abs64 target)
        out[n] = 7;
        n += 1;
        if live.len() >= 15 {
            out[n] = 15;
            n += 1;
        }
    } else if live.len() >= 6 && live[0] == 0xFF && live[1] == 0x25 {
        // jmp qword ptr [rip + disp32] (6B first, then 14B with inline abs64 target)
        out[n] = 6;
        n += 1;
        if live.len() >= 14 {
            out[n] = 14;
            n += 1;
        }
    } else if live.len() >= 6 && live[0] == 0x68 && live[5] == 0xC3 {
        // push imm32; ret
        out[n] = 6;
        n += 1;
    } else if live.len() >= 5 && live[0] == 0xE9 {
        // jmp rel32
        out[n] = 5;
        n += 1;
    } else if live.len() >= 2 && live[0] == 0xEB {
        // jmp rel8
        out[n] = 2;
        n += 1;
    }

    (out, n)
}

/// Verifies `live` bytes against `expected`, handling:
/// 1. Verbatim `1.0.2.1` bytes,
/// 2. VODKA/LARP in-place 9-byte `gs:[0x58]` -> `CALL rel32 + NOP` TLS rewrites,
/// 3. Leading x64 inline detours (`E9`, `FF 25`, `48 B8`, `49 BB`, etc.) + `0xCC`/`0x90`
///    instruction-alignment padding (e.g. LMB 0.9.1 / MinHook / SafetyHook),
/// while strictly verifying the intact trailing bytes of GTA VI `1.0.2.1`.
pub fn match_prologue_hook_tolerant(live: &[u8], expected: &[u8]) -> PrologueMatch {
    if live.len() < expected.len() || expected.is_empty() {
        return PrologueMatch::Mismatch;
    }
    let live = &live[..expected.len()];
    if slice_matches_with_tls_rewrites(live, expected, 0) {
        return PrologueMatch::Exact;
    }

    let min_tail = if expected.len() <= 8 { 1 } else { 8 };
    let max_pad = expected.len().saturating_sub(min_tail).min(28);

    let (cands, count) = detect_detour_candidates(live);
    for &skip in &cands[..count] {
        if skip >= expected.len() {
            continue;
        }
        let padded = skip_hook_padding(live, skip, max_pad);
        if expected.len().saturating_sub(padded) >= min_tail
            && slice_matches_with_tls_rewrites(live, expected, padded)
        {
            return PrologueMatch::Hooked(padded);
        }
        if padded != skip
            && expected.len().saturating_sub(skip) >= min_tail
            && slice_matches_with_tls_rewrites(live, expected, skip)
        {
            return PrologueMatch::Hooked(skip);
        }
    }

    // For long prologues (48B, e.g. `sysCritSec::Lock`), also tolerate any non-standard
    // detour/trampoline in the first <= 24 bytes if `live[0]` is a valid detour/stub prefix
    // and at least 24 trailing bytes match `1.0.2.1` (with TLS rewrites allowed).
    if expected.len() >= 48
        && matches!(
            live[0],
            0xE9 | 0xEB | 0xFF | 0x48 | 0x49 | 0x4C | 0x68 | 0x50 | 0x51 | 0x90 | 0xCC
        )
    {
        for k in 5..=24 {
            if slice_matches_with_tls_rewrites(live, expected, k) {
                return PrologueMatch::Hooked(k);
            }
        }
    }

    PrologueMatch::Mismatch
}

/// Formats bytes as space-separated uppercase hex for diagnostic logging on mismatch.
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let hi = b >> 4;
        let lo = b & 0xF;
        out.push(if hi < 10 { (b'0' + hi) as char } else { (b'A' + hi - 10) as char });
        out.push(if lo < 10 { (b'0' + lo) as char } else { (b'A' + lo - 10) as char });
    }
    out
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
/// desired toggle state, `force` flag, current slot fields, and downstream propagation state
/// (`unlock_sub` from `UNLOCK_IS_UNLOCKED(0x01BAD7D5)` and `flags_bit18` from `0xAB444F8`).
///
/// Crucially, when `desired_active == true`, a slot that already has `Mem=1, Valid=1, St=2`
/// is NOT considered fully applied until `unlock_sub && flags_bit18` are also true — preventing
/// early-boot calls (before save/UnlockMgr finishes initializing) from getting stuck with
/// `Unlock(01BAD7D5)=NO` and `Bit18=0`.
pub const fn decide_apply(
    desired_active: bool,
    force: bool,
    cur_has: u8,
    cur_valid: u8,
    cur_state: u32,
    unlock_sub: bool,
    flags_bit18: bool,
) -> ApplyDecision {
    if !force {
        if desired_active
            && cur_has == 1
            && (cur_valid & 1) == 1
            && cur_state == MEMBERSHIP_STATE_READY
            && unlock_sub
            && flags_bit18
        {
            return ApplyDecision::AlreadySet;
        }
        if !desired_active && cur_has == 0 && (cur_valid & 1) == 1 && !unlock_sub && !flags_bit18 {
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

/// Formats a compact label for a discovered `'90 Annis Elegy` preset.
pub fn format_preset_short(entry: &VehiclePresetEntry) -> String {
    if entry.preset_hash == PRESET_VENTURAS_BLVD_ELEGY {
        return format!("Venturas BLVD (0x{:08X})", entry.preset_hash);
    }
    let kind = if entry.is_non_default { "Custom" } else { "Stock" };
    format!("0x{:08X} ({}m, {kind})", entry.preset_hash, entry.mod_count)
}

// ---------------------------------------------------------------------------
// Async full-ECS vehicle creation (`VehicleCreate_AsyncRequest`, RVA 0x7920B0)
// ---------------------------------------------------------------------------

#[cfg(not(test))]
#[repr(C, align(32))]
struct RawVehicleParams([u8; vp::SIZE]);

#[cfg(not(test))]
impl RawVehicleParams {
    fn addr(&self) -> usize {
        self.0.as_ptr() as usize
    }

    unsafe fn cleanup(&mut self) {
        let p = self.addr();
        let sub_dtor: extern "C" fn(usize) =
            core::mem::transmute(game_addr(layout::VEH_PARAMS_SUB_DTOR.rva));
        let release: extern "C" fn(usize) =
            core::mem::transmute(game_addr(layout::VEH_PARAMS_RELEASE.rva));
        let free: extern "C" fn(usize) =
            core::mem::transmute(game_addr(layout::GAME_FREE.rva));

        let q = p + vp::SUB_OBJECT;
        engine::wr::<u64>(q + vp::SUB_OBJECT_TAG, vp::SUB_OBJECT_TAG_VALUE);
        sub_dtor(q);
        engine::wr::<u64>(p + vp::BUFFER_A_TAG, vp::BUFFER_A_TAG_VALUE);
        engine::wr::<u32>(p + vp::BUFFER_A_LEN, 0);
        let a = engine::rd::<usize>(p + vp::BUFFER_A);
        if a != 0 {
            free(a);
        }
        engine::wr::<u32>(p + vp::BUFFER_A_CAP, 0);
        engine::wr::<u64>(p + vp::BUFFER_A, 0);
        release(engine::rd::<usize>(p + vp::RESOURCE));
        engine::wr::<u32>(p + vp::BUFFER_B_LEN, 0);
        let b = engine::rd::<usize>(p + vp::BUFFER_B);
        if b != 0 {
            free(b);
        }
    }
}

#[cfg(not(test))]
static VEH_REQUESTS: [(AtomicU32, AtomicUsize); 8] =
    [const { (AtomicU32::new(0), AtomicUsize::new(0)) }; 8];

#[cfg(not(test))]
extern "C" fn on_vehicle_request_created(_storage: usize, id: u32, veh: usize) {
    for (k, v) in &VEH_REQUESTS {
        if k.load(Ordering::Acquire) == id.wrapping_add(1) {
            v.store(if veh == 0 { usize::MAX } else { veh }, Ordering::Release);
            return;
        }
    }
}

/// Submits an official RAGE9 async `VehicleCreate_AsyncRequest` (`RVA 0x0079_20B0`) for a loaded
/// vehicle model. Unlike bare `g.spawn_vehicle`, this builds a complete `CVehicle` with ECS
/// customization component `0x1E` and working lights/parts so `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH`
/// applies cleanly without crashing.
#[cfg(not(test))]
pub fn request_full_vehicle(model_hash: u64, at: Vec3, heading: f32) -> Option<u32> {
    let (res, live, read_n) =
        verify_site(RVA_VEHICLE_CREATE_REQUEST, &PROLOGUE_VEHICLE_CREATE_REQUEST);
    if !res.is_ok() {
        let dump_n = read_n.min(32);
        viper::log!(
            "offline_gtaplus: VehicleCreate_AsyncRequest (RVA 0x{RVA_VEHICLE_CREATE_REQUEST:X}) mismatch; live[0..{dump_n}]=[{}]",
            format_hex_bytes(&live[..dump_n])
        );
        return None;
    }

    let info = engine::lookup_model(model_hash)?;
    if !engine::model_loaded(info.id) {
        return None;
    }
    let slot = VEH_REQUESTS
        .iter()
        .find(|(k, _)| k.load(Ordering::Acquire) == 0)?;

    #[repr(C, align(32))]
    struct Functor([usize; 4]);

    let mut params = Box::new(RawVehicleParams([0u8; vp::SIZE]));
    let p = params.addr();

    // SAFETY: Verified 1.0.2.1 `VehicleCreate_AsyncRequest` & `vehicle_params` layout.
    let id = unsafe {
        let ctor: extern "C" fn(usize) =
            core::mem::transmute(game_addr(layout::VEH_PARAMS_CTOR.rva));
        ctor(p);

        let [r, f, u] = math::basis(heading);
        for &(off, v) in vp::DEFAULTS {
            match v {
                vp::Value::U8(x) => engine::wr(p + off, x),
                vp::Value::U16(x) => engine::wr(p + off, x),
                vp::Value::U32(x) => engine::wr(p + off, x),
                vp::Value::F32(x) => engine::wr(p + off, x),
            }
        }
        engine::wr::<u32>(p + vp::MODEL_ID, info.id);
        engine::wr::<u64>(p + vp::KIND, vp::KIND_VALUE);
        engine::wr::<u16>(p + vp::ENTITY_TYPE, vp::ENTITY_TYPE_VALUE);
        for (i, row) in [r, f, u, at].into_iter().enumerate() {
            engine::wr::<[f32; 4]>(p + vp::MATRIX + 16 * i, [row.x, row.y, row.z, 0.0]);
        }
        let counter_addr = game_addr(layout::VEHICLE_COUNTER);
        let c = engine::rd::<u32>(counter_addr).wrapping_add(1);
        engine::wr::<u32>(counter_addr, c);
        engine::wr::<u32>(p + vp::COUNTER, c);

        let nul = game_addr(RVA_NULLSUB);
        let cb: extern "C" fn(usize, u32, usize) = on_vehicle_request_created;
        let created = Functor([1, cb as usize, nul, nul]);
        let other = Functor([0, nul, nul, nul]);
        let extra = Functor([0; 4]);
        let req_fn: extern "C" fn(*const Functor, *const Functor, usize, *const Functor) -> i32 =
            core::mem::transmute(game_addr(RVA_VEHICLE_CREATE_REQUEST));
        let id = req_fn(&created, &other, p, &extra);
        params.cleanup();
        id
    };

    if id == -1 {
        return None;
    }
    slot.1.store(0, Ordering::Release);
    slot.0.store((id as u32).wrapping_add(1), Ordering::Release);
    Some(id as u32)
}

/// Polls an in-flight [`request_full_vehicle`] request:
/// - `Some(None)` while still building,
/// - `Some(Some(veh_ptr))` once built (and releases the tracking slot),
/// - `None` if refused or unknown.
#[cfg(not(test))]
pub fn poll_full_vehicle(id: u32) -> Option<Option<usize>> {
    let (k, v) = VEH_REQUESTS
        .iter()
        .find(|(k, _)| k.load(Ordering::Acquire) == id.wrapping_add(1))?;
    match v.load(Ordering::Acquire) {
        0 => Some(None),
        veh => {
            k.store(0, Ordering::Release);
            (veh != usize::MAX).then_some(Some(veh))
        }
    }
}

#[cfg(not(test))]
pub fn forget_full_vehicle(id: u32) {
    for (k, _) in &VEH_REQUESTS {
        if k.load(Ordering::Acquire) == id.wrapping_add(1) {
            k.store(0, Ordering::Release);
            return;
        }
    }
}

/// Pre-flight guard for `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH`: verifies that `veh_ptr`
/// has a non-null ECS customization component `0x1E` (`RVA 0x04E6_8150`), making the NULL
/// dereference crash at `RVA 0x3815DCB` impossible.
#[cfg(not(test))]
pub fn vehicle_has_mod_component(veh_ptr: usize) -> bool {
    if !plausible(veh_ptr) {
        return false;
    }
    let (res, _, _) = verify_site(RVA_ECS_GET_MOD_COMP, &PROLOGUE_ECS_GET_MOD_COMP);
    if !res.is_ok() {
        return false;
    }
    // SAFETY: Guarded read of `CVehicle + 0x9C` + verified pure ECS table lookup `0x144E68150`.
    unsafe {
        let Some(ecs_id) = try_rd::<u32>(veh_ptr + VEHICLE_OFF_ECS_ID) else {
            return false;
        };
        if !is_valid_vehicle_ecs_id(ecs_id) {
            return false;
        }
        let get_comp: extern "C" fn(u32) -> usize =
            core::mem::transmute(game_addr(RVA_ECS_GET_MOD_COMP));
        plausible(get_comp(ecs_id))
    }
}

// ---------------------------------------------------------------------------
// Runtime verification, apply, preset discovery, and diagnostics (Windows)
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
    pub unlock_sub_alt: Option<bool>,
    pub sub_status: Option<u8>,
    pub store_sub_active_bit: Option<bool>,
    pub flags_bit15_spec_ed: bool,
    pub flags_bit16_vc_pack: bool,
    pub flags_bit17_preorder: bool,
    pub flags_bit18: bool,
}

impl Diagnostics {
    #[inline]
    pub const fn is_fully_active(&self) -> bool {
        self.build_ok
            && self.has_membership
            && self.is_valid
            && self.mem_state == MEMBERSHIP_STATE_READY
            && matches!(self.unlock_sub, Some(true))
            && self.flags_bit18
    }
}

#[cfg(not(test))]
fn verify_site(rva: u32, expected: &[u8]) -> (PrologueMatch, [u8; 48], usize) {
    let addr = game_addr(rva);
    let mut buf = [0u8; 48];
    let n = expected.len().min(buf.len());
    // SAFETY: `try_read_bytes` safely guards reads against faults via VEH/VirtualQuery.
    if !unsafe { viper_rt::sys::try_read_bytes(addr, &mut buf[..n]) } {
        return (PrologueMatch::Mismatch, buf, 0);
    }
    (match_prologue_hook_tolerant(&buf[..n], expected), buf, n)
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
        let (res, live, read_n) = verify_site(rva, expected);
        match res {
            PrologueMatch::Exact => {}
            PrologueMatch::Hooked(len) => {
                hooked_count = hooked_count.saturating_add(1);
                viper::log!(
                    "offline_gtaplus: {name} (RVA 0x{rva:X}) has {len}-byte detour/padding, tail verified"
                );
            }
            PrologueMatch::Mismatch => {
                let dump_n = read_n.min(32);
                viper::log!(
                    "offline_gtaplus: prologue mismatch at {name} (RVA 0x{rva:X}); live[0..{dump_n}]=[{}]; disabling",
                    format_hex_bytes(&live[..dump_n])
                );
                *cache = BuildCheck::Mismatch { failed_site: name };
                return *cache;
            }
        }
    }
    *cache = BuildCheck::Verified { hooked_count };
    *cache
}

#[cfg(not(test))]
pub fn apply_membership(
    g: &Game<'_>,
    cache: &mut BuildCheck,
    active: bool,
    force: bool,
) -> ApplyOutcome {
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
    let flags_word = unsafe { try_rd::<u32>(game_addr(RVA_ENTITLEMENT_FLAGS_WORD)) }.unwrap_or(0);
    let flags_bit18 = (flags_word & ENTITLEMENT_FLAG_SUBSCRIPTION_BIT) != 0;
    let unlock_sub = unsafe {
        let mut a_unl = Args::new();
        a_unl.u32(HASH_UNLOCK_SUBSCRIPTION);
        g.call_by_hash(HASH_UNLOCK_IS_UNLOCKED, &a_unl, 1)
            .map(|r| r.bool())
            .unwrap_or(false)
    };

    let info = match decide_apply(
        active,
        force,
        cur_has,
        cur_valid,
        cur_state,
        unlock_sub,
        flags_bit18,
    ) {
        ApplyDecision::AlreadySet => return ApplyOutcome::AlreadySet { gamer, active },
        ApplyDecision::Write(info) => info,
    };

    let mutex_addr = game_addr(RVA_MEMBERSHIP_MUTEX);
    let state: u32 = MEMBERSHIP_STATE_READY;

    // SAFETY:
    // - All 5 prologues were verified (hook-tolerant + TLS-rewrite-aware) for GTA VI 1.0.2.1.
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

/// Enumerates all live `CVehiclePreset` entries registered for `'90 Annis Elegy`
/// (`MODEL_ELEGY_HASH`) from GTA VI `1.0.2.1`'s `g_VehPresetMgr` (`RVA 0x0A92_2F18`),
/// returning them ranked with the verified Venturas BLVD Elegy (`0xCBDEC502`) pinned first.
#[cfg(not(test))]
pub fn discover_elegy_presets() -> Vec<VehiclePresetEntry> {
    let mut out = Vec::new();

    // Verify `ApplyPreset` prologue before reading `g_VehPresetMgr` / `g_HeapBase`.
    let (res, live, read_n) = verify_site(RVA_APPLY_VEH_PRESET, &PROLOGUE_APPLY_VEH_PRESET);
    if !res.is_ok() {
        let dump_n = read_n.min(32);
        viper::log!(
            "offline_gtaplus: ApplyVehPreset (RVA 0x{RVA_APPLY_VEH_PRESET:X}) mismatch; live[0..{dump_n}]=[{}]; skipping preset scan",
            format_hex_bytes(&live[..dump_n])
        );
        return out;
    }

    // SAFETY: Every pointer is validated with `plausible()` and every read goes through `try_rd`.
    unsafe {
        let mgr = try_rd::<usize>(game_addr(RVA_VEH_PRESET_MGR_PTR)).unwrap_or(0);
        let heap = try_rd::<usize>(game_addr(RVA_COMPACT_HEAP_BASE_PTR)).unwrap_or(0);
        if !plausible(mgr) || !plausible(heap) {
            return out;
        }
        let count = try_rd::<u32>(mgr + PRESET_COLL_OFF_COUNT).unwrap_or(0) as usize;
        let arr = try_rd::<usize>(mgr + PRESET_COLL_OFF_ARRAY).unwrap_or(0);
        if count == 0 || !plausible(arr) {
            return out;
        }
        let limit = count.min(MAX_PRESET_SCAN);
        for i in 0..limit {
            let Some(off) = try_rd::<u32>(arr + i * 4) else {
                break;
            };
            if off == 0 {
                continue;
            }
            let Some(entry) = heap.checked_add(off as usize) else {
                continue;
            };
            if !plausible(entry) {
                continue;
            }
            let valid = try_rd::<u8>(entry + PRESET_ENTRY_OFF_VALID).unwrap_or(0);
            if valid != 1 {
                continue;
            }
            let model_mm3 = try_rd::<u64>(entry + PRESET_ENTRY_OFF_MODEL_MM3).unwrap_or(0);
            if model_mm3 != MODEL_ELEGY_HASH {
                continue;
            }
            let preset_hash = try_rd::<u32>(entry + PRESET_ENTRY_OFF_HASH).unwrap_or(0);
            if preset_hash == 0 {
                continue;
            }
            let data = try_rd::<usize>(entry + PRESET_ENTRY_OFF_DATA).unwrap_or(0);
            let (item_hash, mod_count, is_non_default) = if plausible(data) {
                let item = try_rd::<u32>(data + PRESET_DATA_OFF_ITEM_HASH).unwrap_or(0);
                let mods = try_rd::<u32>(data + PRESET_DATA_OFF_MOD_COUNT).unwrap_or(0);
                let flags = try_rd::<u8>(data + PRESET_DATA_OFF_FLAGS).unwrap_or(0);
                (item, mods, (flags & 1) != 0)
            } else {
                (0, 0, false)
            };
            out.push(VehiclePresetEntry {
                preset_hash,
                item_hash,
                mod_count,
                is_non_default,
            });
        }
    }

    rank_elegy_presets(&mut out);
    out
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
        d.flags_bit15_spec_ed = (flags_word & ENTITLEMENT_FLAG_SPEC_ED_BIT) != 0;
        d.flags_bit16_vc_pack = (flags_word & ENTITLEMENT_FLAG_VC_PACK_BIT) != 0;
        d.flags_bit17_preorder = (flags_word & ENTITLEMENT_FLAG_PREORDER_BIT) != 0;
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

        let mut a_unl_alt = Args::new();
        a_unl_alt.u32(HASH_UNLOCK_SUBSCRIPTION_ALT);
        d.unlock_sub_alt = g
            .call_by_hash(HASH_UNLOCK_IS_UNLOCKED, &a_unl_alt, 1)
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
    use alloc::vec;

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
    fn critsec_lock_accepts_bobinson_vodka_larp_tls_rewrite() {
        // Exact 32-byte capture from bobinson's VODKA/LARP log (`offline_gtaplus_beta2`),
        // followed by the stock 1.0.2.1 tail bytes 32..48.
        let mut vodka_live = PROLOGUE_CRITSEC_LOCK;
        vodka_live[..32].copy_from_slice(&[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69,
            0x1C, 0x48, 0x8B, 0x19, 0xE8, 0xA9, 0xB4, 0xFE, 0xFF, 0x0F, 0x1F, 0x40, 0x00, 0x48,
            0x89, 0xCE, 0x48, 0x8B,
        ]);
        assert_eq!(
            match_prologue_hook_tolerant(&vodka_live, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Exact
        );

        // VODKA/LARP TLS rewrite PLUS an LMB/MinHook E9 detour + 0xCC padding at byte 0!
        let mut vodka_plus_lmb = vodka_live;
        vodka_plus_lmb[0..5].copy_from_slice(&[0xE9, 0x11, 0x22, 0x33, 0x44]);
        vodka_plus_lmb[5..12].fill(0xCC);
        assert_eq!(
            match_prologue_hook_tolerant(&vodka_plus_lmb, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(12)
        );

        // Alternate TLS rewrite using 4x 0x90 NOPs after `E8 rel32`
        let mut tls_nop4 = PROLOGUE_CRITSEC_LOCK;
        tls_nop4[18..27].copy_from_slice(&[0xE8, 0x01, 0x02, 0x03, 0x04, 0x90, 0x90, 0x90, 0x90]);
        assert_eq!(
            match_prologue_hook_tolerant(&tls_nop4, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Exact
        );

        // Corrupting the 4-byte NOP trailer inside the TLS window must still fail
        let mut bad_tls = vodka_live;
        bad_tls[23] = 0xCC;
        assert_eq!(
            match_prologue_hook_tolerant(&bad_tls, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Mismatch
        );

        // Corrupting bytes outside the TLS window (different game build) must still fail
        let mut wrong_build = vodka_live;
        wrong_build[40] ^= 0xFF;
        assert_eq!(
            match_prologue_hook_tolerant(&wrong_build, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Mismatch
        );
    }

    #[test]
    fn prologue_matching_exact_and_hook_tolerant_with_padding() {
        // Exact match
        let exact = match_prologue_hook_tolerant(&PROLOGUE_CRITSEC_LOCK, &PROLOGUE_CRITSEC_LOCK);
        assert_eq!(exact, PrologueMatch::Exact);
        assert!(exact.is_ok());

        // E9 rel32 (5B) with no padding
        let mut e9 = PROLOGUE_CRITSEC_LOCK;
        e9[0] = 0xE9;
        e9[1..5].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        assert_eq!(
            match_prologue_hook_tolerant(&e9, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(5)
        );

        // E9 rel32 + 0xCC padding up to byte 12 (LMB 0.9.1 / SafetyHook / Detours on 0x4B40!)
        let mut e9_cc = e9;
        e9_cc[5..12].fill(0xCC);
        assert_eq!(
            match_prologue_hook_tolerant(&e9_cc, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(12)
        );

        // E9 rel32 + 0x90 NOP padding up to byte 15
        let mut e9_nop = e9;
        e9_nop[5..15].fill(0x90);
        assert_eq!(
            match_prologue_hook_tolerant(&e9_nop, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(15)
        );

        // FF 25 rel32 (6B) + 0x90 padding
        let mut ff25 = PROLOGUE_CRITSEC_LOCK;
        ff25[0..6].copy_from_slice(&[0xFF, 0x25, 0xAA, 0xBB, 0xCC, 0xDD]);
        ff25[6..8].fill(0x90);
        assert_eq!(
            match_prologue_hook_tolerant(&ff25, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(8)
        );

        // FF 25 00 00 00 00 <8-byte addr> (14B) + 1 byte 0x90 padding at byte 14
        let mut ff25_abs_pad = PROLOGUE_CRITSEC_LOCK;
        ff25_abs_pad[0..6].copy_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
        ff25_abs_pad[6..14].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
        ff25_abs_pad[14] = 0x90;
        assert_eq!(
            match_prologue_hook_tolerant(&ff25_abs_pad, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(15)
        );

        // 48 B8 imm64 FF E0 (12B) + 0x90 padding
        let mut mov_jmp = PROLOGUE_CRITSEC_LOCK;
        mov_jmp[0..2].copy_from_slice(&[0x48, 0xB8]);
        mov_jmp[2..10].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04]);
        mov_jmp[10..12].copy_from_slice(&[0xFF, 0xE0]);
        mov_jmp[12..15].fill(0x90);
        assert_eq!(
            match_prologue_hook_tolerant(&mov_jmp, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(15)
        );

        // 49 BB imm64 41 FF E3 (13B) + 0xCC padding
        let mut r11_jmp = PROLOGUE_CRITSEC_LOCK;
        r11_jmp[0..2].copy_from_slice(&[0x49, 0xBB]);
        r11_jmp[2..10].copy_from_slice(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]);
        r11_jmp[10..13].copy_from_slice(&[0x41, 0xFF, 0xE3]);
        r11_jmp[13..15].fill(0xCC);
        assert_eq!(
            match_prologue_hook_tolerant(&r11_jmp, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(15)
        );

        // Exotic 18-byte detour on 48B CritSecLock with 30 intact trailing bytes
        let mut exotic = PROLOGUE_CRITSEC_LOCK;
        exotic[0] = 0x50;
        for b in &mut exotic[1..18] {
            *b = 0xAA;
        }
        assert_eq!(
            match_prologue_hook_tolerant(&exotic, &PROLOGUE_CRITSEC_LOCK),
            PrologueMatch::Hooked(18)
        );

        // Wrong tail even with E9 must be rejected (different game build)
        let mut bad_tail = e9_cc;
        bad_tail[40] ^= 0xFF;
        let bad_tail_res = match_prologue_hook_tolerant(&bad_tail, &PROLOGUE_CRITSEC_LOCK);
        assert_eq!(bad_tail_res, PrologueMatch::Mismatch);
        assert!(!bad_tail_res.is_ok());

        // Random bytes without detour rejected
        let mut bad = PROLOGUE_SET_MEMBERSHIP_INFO;
        bad[0] = 0x90;
        assert_eq!(
            match_prologue_hook_tolerant(&bad, &PROLOGUE_SET_MEMBERSHIP_INFO),
            PrologueMatch::Mismatch
        );

        // Short 7-byte GetLocalGamerIndex exact + E9 hooked
        assert_eq!(
            match_prologue_hook_tolerant(
                &PROLOGUE_GET_LOCAL_GAMER_INDEX,
                &PROLOGUE_GET_LOCAL_GAMER_INDEX
            ),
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
    fn elegy_preset_ranking_pins_venturas_blvd_first() {
        let mut list = vec![
            VehiclePresetEntry {
                preset_hash: 0x53AA_EDF4,
                item_hash: 0x6E01_1784,
                mod_count: 194,
                is_non_default: true,
            },
            VehiclePresetEntry {
                preset_hash: 0x1111_1111,
                item_hash: 0x6E01_1784,
                mod_count: 6,
                is_non_default: false,
            },
            VehiclePresetEntry {
                preset_hash: PRESET_VENTURAS_BLVD_ELEGY,
                item_hash: 0x6E01_1784,
                mod_count: 187,
                is_non_default: true,
            },
            VehiclePresetEntry {
                preset_hash: PRESET_VENTURAS_BLVD_ELEGY,
                item_hash: 0x6E01_1784,
                mod_count: 187,
                is_non_default: true, // Duplicate
            },
        ];

        rank_elegy_presets(&mut list);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].preset_hash, PRESET_VENTURAS_BLVD_ELEGY);
        assert_eq!(list[1].preset_hash, 0x53AA_EDF4);
        assert_eq!(list[2].preset_hash, 0x1111_1111);
        assert_eq!(format_preset_short(&list[0]), "Venturas BLVD (0xCBDEC502)");
        assert_eq!(format_preset_short(&list[1]), "0x53AAEDF4 (194m, Custom)");
        assert_eq!(format_preset_short(&list[2]), "0x11111111 (6m, Stock)");
    }

    #[test]
    fn ecs_entity_id_validation_matches_engine() {
        assert!(is_valid_vehicle_ecs_id(0x0004_0B46));
        assert!(is_valid_vehicle_ecs_id(0x1204_0001));
        assert!(!is_valid_vehicle_ecs_id(0x0000_0B46));
        assert!(!is_valid_vehicle_ecs_id(0x0008_0B46));
        assert!(!is_valid_vehicle_ecs_id(0));
    }

    #[test]
    fn hex_formatter_renders_uppercase_bytes() {
        assert_eq!(format_hex_bytes(&[0xE9, 0x05, 0xCC, 0x90]), "E9 05 CC 90");
        assert_eq!(format_hex_bytes(&[]), "");
    }

    #[test]
    fn state_transitions_wait_for_unlock_and_bit18_propagation() {
        // Uninitialized slot -> apply ON writes active info
        assert_eq!(
            decide_apply(true, false, 0, 0, 0, false, false),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Early-boot race (bobinson beta3 t=0.123s): Mem=1, Valid=1, St=2, but Unlock(01BAD7D5)=NO
        // and Bit18=0 -> MUST re-broadcast SetMembershipInfo until both flip active!
        assert_eq!(
            decide_apply(true, false, 1, 1, MEMBERSHIP_STATE_READY, false, false),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        assert_eq!(
            decide_apply(true, false, 1, 1, MEMBERSHIP_STATE_READY, true, false),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        assert_eq!(
            decide_apply(true, false, 1, 1, MEMBERSHIP_STATE_READY, false, true),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Fully propagated (Mem=1 + Valid=1 + St=2 + Unlock=YES + Bit18=1) -> true no-op on poll
        assert_eq!(
            decide_apply(true, false, 1, 1, MEMBERSHIP_STATE_READY, true, true),
            ApplyDecision::AlreadySet
        );
        // Force re-apply writes even when fully active
        assert_eq!(
            decide_apply(true, true, 1, 1, MEMBERSHIP_STATE_READY, true, true),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Valid bit missing -> re-apply writes
        assert_eq!(
            decide_apply(true, false, 1, 0, MEMBERSHIP_STATE_READY, true, true),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // State not READY (e.g. reset to 0) -> re-apply writes
        assert_eq!(
            decide_apply(true, false, 1, 1, 0, true, true),
            ApplyDecision::Write(RlScMembershipInfo::active())
        );
        // Toggle OFF from active -> writes inactive info
        assert_eq!(
            decide_apply(false, false, 1, 1, MEMBERSHIP_STATE_READY, true, true),
            ApplyDecision::Write(RlScMembershipInfo::inactive())
        );
        // Toggle OFF while downstream Unlock/Bit18 still clearing -> keeps writing OFF
        assert_eq!(
            decide_apply(false, false, 0, 1, MEMBERSHIP_STATE_READY, true, false),
            ApplyDecision::Write(RlScMembershipInfo::inactive())
        );
        // Fully OFF -> no-op
        assert_eq!(
            decide_apply(false, false, 0, 1, MEMBERSHIP_STATE_READY, false, false),
            ApplyDecision::AlreadySet
        );
    }
}
