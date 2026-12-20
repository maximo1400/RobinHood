//! The 265 natives of Game.exe, from the `_SIG` table of `tools/rhscript.py` (which also has their
//! purpose, confidence and addresses): name, arguments and result.

use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// plain integer
    Int,
    /// 0/1 flag
    Bool,
    /// IEEE float (raw 4 bytes)
    Float,
    /// any actor handle (character/animation/cart/object; type at actor+4)
    Actor,
    /// player-character actor
    Pc,
    /// NPC actor
    Npc,
    /// human character (PC or NPC)
    Human,
    /// soldier NPC
    Soldier,
    /// object actor
    Object,
    /// scroll object (subtype 0xc)
    Scroll,
    /// target actor
    Target,
    /// background animation/FX actor (type&3 == 1)
    Anim,
    /// gate/door handle (#4)
    Gate,
    /// patch handle (#5)
    Patch,
    /// location handle (#6)
    Location,
    /// sector/script-zone location (location with +0xbc == 2)
    Zone,
    /// sound source (#7)
    Sound,
    /// building handle (#8)
    Building,
    /// patrol path handle (#9)
    Path,
    /// text/objective/dialog id
    Text,
    /// script message id (ProcessMessage arg 1)
    Msg,
    /// character animation id
    AnimId,
    /// PC action id
    Action,
    /// direction 0..15 (-1 keep)
    Dir,
    /// posture code
    Posture,
    /// movement style (0 walk, 1 run, ...)
    Style,
    /// repulsive-point handle (#224)
    Repulsor,
    /// value of unknown kind
    Any,
}

impl ArgKind {
    pub const fn is_handle(self) -> bool {
        use ArgKind::*;
        !matches!(self, Int | Bool | Float | Text | Msg | AnimId | Action | Dir | Posture | Style | Any)
    }
}

impl core::fmt::Display for ArgKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::AnimId => f.write_str("anim_id"),
            k => write!(f, "{}", format!("{k:?}").to_lowercase()),
        }
    }
}

/// Signature of one native.
#[derive(Debug)]
pub struct NativeSig {
    pub index: u16,
    pub name: &'static str,
    pub args: &'static [ArgKind],
    pub returns: Option<ArgKind>,
}

impl NativeSig {
    /// What the thunk leaves in `eax`: nothing for a void native, one byte for a `bool`.
    pub fn mask(&self, ret: Value) -> Value {
        match self.returns {
            None => Value::ZERO,
            Some(ArgKind::Bool) => Value(ret.0 & 0xff),
            Some(_) => ret,
        }
    }
}

macro_rules! natives {
    (@ret) => { None };
    (@ret $ret:ident) => { Some($ret) };
    ($($i:literal $name:ident($($arg:ident),*) $(-> $ret:ident)?;)*) => {
        pub static NATIVES: [NativeSig; 265] = {
            use ArgKind::*;
            [$(NativeSig { index: $i, name: stringify!($name), args: &[$($arg),*], returns: natives!(@ret $($ret)?) }),*]
        };
    };
}

natives! {
    0 InitScriptGlobal(Int, Int);
    1 SetScriptGlobal(Int, Int);
    2 GetScriptGlobal(Int) -> Int;
    3 GetActor(Int) -> Actor;
    4 GetGate(Int) -> Gate;
    5 GetPatch(Int) -> Patch;
    6 GetLocation(Int) -> Location;
    7 GetSoundSource(Int) -> Sound;
    8 GetBuilding(Int) -> Building;
    9 GetPath(Int) -> Path;
    10 GetActorIndex(Actor) -> Int;
    11 GetGateIndex(Gate) -> Int;
    12 GetPatchIndex(Patch) -> Int;
    13 GetLocationIndex(Location) -> Int;
    14 GetSoundSourceIndex(Sound) -> Int;
    15 GetBuildingIndex(Building) -> Int;
    16 GetPathIndex(Path) -> Int;
    17 ShowDialogBox(Int);
    18 CameraScrollTo(Location) -> Bool;
    19 CameraMoveTo(Location, Float) -> Bool;
    20 CameraJumpTo(Location) -> Bool;
    21 SetZoom(Float) -> Bool;
    22 ShowMinimap(Bool) -> Bool;
    23 OpenCheatConsole();
    24 SetMinimapDisplay(Actor, Int);
    25 ForceEmergencyBox(Zone, Int);
    26 AddObjective(Text, Bool);
    27 CompleteObjective(Text);
    28 SetMissionEndState(Int);
    29 SetMissionEndFlag();
    30 BeginSequence() -> Bool;
    31 EndSequence() -> Bool;
    32 IncrementSequenceLevel() -> Int;
    33 RecordScrollCameraTo(Location) -> Bool;
    34 RecordJumpCameraTo(Location) -> Bool;
    35 RecordSetZoom(Float) -> Bool;
    36 RecordDisplayMap(Int) -> Bool;
    37 RecordActionAvailable(Pc, Action, Bool) -> Bool;
    38 RecordCharacterAvailable(Pc, Bool) -> Bool;
    39 RecordLockCameraOn(Actor) -> Bool;
    40 RecordClearCameraLock() -> Bool;
    41 RecordPlayDialog(Text) -> Bool;
    42 RecordMoveCameraTo(Location, Int) -> Bool;
    43 RecordSendMessage(Actor, Msg);
    44 RecordSendMessageWithArguments(Actor, Msg, Int, Int);
    45 RecordMove(Actor, Location, Style) -> Bool;
    46 RecordEnterGame(Actor, Location, Dir, Style) -> Bool;
    47 RecordMoveAndFace(Actor, Location, Dir, Style) -> Bool;
    48 RecordTurnTo(Actor, Location) -> Bool;
    49 RecordPlayAnim(Actor, AnimId) -> Bool;
    50 RecordPlayAnimLoop(Actor, AnimId) -> Bool;
    51 RecordPlayAnimFreeze(Actor, AnimId) -> Bool;
    52 RecordLockAI(Actor) -> Bool;
    53 RecordUnlockAI(Actor) -> Bool;
    54 RecordLockUser() -> Bool;
    55 RecordUnLockUser() -> Bool;
    56 RecordTimer(Int) -> Bool;
    57 RecordSeekActor(Actor, Actor, Style, Float) -> Bool;
    58 Stub58(Any) -> Bool;
    59 RecordAction(Actor, Action, Int) -> Bool;
    60 RecordReplaceAnim(Actor, AnimId, AnimId) -> Bool;
    61 RecordRestoreAnim(Actor, AnimId) -> Bool;
    62 RecordSpeakPC(Pc, Text, Int) -> Bool;
    63 RecordTakeCorpse(Pc, Actor, Bool) -> Bool;
    64 RecordEnterBuilding(Actor, Location, Style) -> Bool;
    65 RecordLeaveCorpse(Pc) -> Bool;
    66 RecordRestartAnimation(Anim) -> Bool;
    67 RecordStartMobileElement(Int);
    68 RecordStopMobileElement(Int);
    69 RecordSpeak(Human, Text) -> Bool;
    70 RecordSeekActorMessage(Actor, Actor, Style, Float, Actor, Msg) -> Bool;
    71 RecordSeekActorMessageWithArguments(Actor, Actor, Style, Float, Actor, Msg, Int, Int) -> Bool;
    72 RecordActiveMobileElement(Int);
    73 RecordDeactivateMobileElement(Int);
    74 GetContextActor() -> Actor;
    75 GetNumberOfActors() -> Int;
    76 IsActorAnimation(Actor) -> Bool;
    77 IsActorObject(Actor) -> Bool;
    78 IsActorCharacter(Actor) -> Bool;
    79 IsActorPC(Actor) -> Bool;
    80 IsActorNPC(Actor) -> Bool;
    81 IsActorSoldier(Actor) -> Bool;
    82 IsActorCivilian(Actor) -> Bool;
    83 IsActorAnimal(Actor) -> Bool;
    84 IsActorCart(Actor) -> Bool;
    85 IsNull(Any) -> Bool;
    86 IsSame(Any, Any) -> Bool;
    87 IsActorDead(Actor) -> Bool;
    88 IsActorKO(Actor) -> Bool;
    89 IsActorTied(Actor) -> Bool;
    90 IsActorHS(Actor) -> Bool;
    91 GetPosture(Human) -> Posture;
    92 SetPosture(Human, Posture);
    93 GetActorDirection(Actor) -> Dir;
    94 SetActorDirection(Actor, Dir) -> Bool;
    95 GetActorLocation(Actor) -> Location;
    96 SetActorLocation(Actor, Location) -> Bool;
    97 IsCharacterInside(Actor, Zone) -> Bool;
    98 IsActorInBuilding(Actor, Building) -> Bool;
    99 UnBlip(Actor) -> Bool;
    100 GetMovementStyle(Actor) -> Bool;
    101 GetAction(Actor) -> Action;
    102 InflictPain(Actor, Int, Bool);
    103 StopActor(Actor) -> Bool;
    104 NPCSees(Npc, Human) -> Bool;
    105 EnableViewCone(Npc);
    106 GetDisplayOutlines() -> Bool;
    107 SetDisplayOutlines(Bool);
    108 CallFilterAIEvent(Any, Int, Int) -> Bool;
    109 SendMessage(Actor, Msg);
    110 SendMessageWithArguments(Actor, Msg, Int, Int);
    111 GetNullActor() -> Actor;
    112 Select(Int) -> Bool;
    113 Deactivate(Actor) -> Bool;
    114 Activate(Actor) -> Bool;
    115 SetActionAvailable(Pc, Action, Bool) -> Bool;
    116 SetCharacterAvailable(Pc, Bool) -> Bool;
    117 SetProperty(Actor, Int, Int) -> Bool;
    118 GetProperty(Actor, Int) -> Int;
    119 IsAnyCivilianDead() -> Bool;
    120 IsAnySoldierDead() -> Bool;
    121 GetMaxSoldierAlertState() -> Int;
    122 GetMaxCivilianAlertState() -> Int;
    123 SetAlertState(Npc, Int) -> Bool;
    124 GetAlertState(Npc) -> Int;
    125 SetAIState(Npc, Int) -> Bool;
    126 GetAIState(Npc) -> Int;
    127 SetAIAttitude(Npc, Int) -> Bool;
    128 GetAttitude(Npc) -> Int;
    129 SetAILevel(Npc, Int, Int) -> Bool;
    130 StareAtActor(Npc, Actor, Int);
    131 StareAtLocation(Npc, Location, Int);
    132 SetPatrolPath(Npc, Path);
    133 SetPost(Npc, Location, Dir);
    134 LockAI(Actor, Bool);
    135 UnlockAI(Actor);
    136 ForceBattleDecision(Soldier, Int);
    137 MakeNoise(Location, Int);
    138 Freeze(Human, Bool);
    139 SetEngineFlag4d84(Bool);
    140 SetPathWalkingStyle(Npc, Style);
    141 GetRank(Soldier) -> Int;
    142 IsAnimationActive(Anim) -> Bool;
    143 SetAnimationState(Anim, Bool) -> Bool;
    144 IsPatchActive(Patch) -> Bool;
    145 ActivatePatch(Patch) -> Bool;
    146 DeactivatePatch(Patch) -> Bool;
    147 StopAllScriptSounds() -> Bool;
    148 RestartAmbientSounds() -> Bool;
    149 PlaySoundSource(Sound) -> Bool;
    150 StopSoundSource(Sound) -> Bool;
    151 DestroySoundSource(Sound) -> Bool;
    152 RemoveActorFromBuilding(Actor) -> Bool;
    153 RemoveActorFromScriptZone(Actor, Zone) -> Bool;
    154 AddActorToScriptZone(Actor, Zone) -> Bool;
    155 Stub155(Any);
    156 PutActorInBuilding(Actor, Building);
    157 SetSectorActive(Zone, Bool);
    158 GetFirstActorInSector(Zone) -> Actor;
    159 GetNullLocation() -> Location;
    160 GetDistance(Location, Location) -> Int;
    161 Random(Int) -> Int;
    162 DebugPrint(Int);
    163 GetNumberOfGangMembers() -> Int;
    164 GetGangMemberPC(Int) -> Pc;
    165 AddPCToNextMissionTeam(Pc);
    166 RemovePCFromNextMissionTeam(Pc);
    167 GetNumberOfMissionTeamProfiles() -> Int;
    168 GetMissionTeamPC(Int) -> Pc;
    169 IsPCInMissionTeam(Pc) -> Bool;
    170 IsMissionTeamComplete() -> Bool;
    171 GetCampaignCurrent171() -> Int;
    172 GetCampaignCurrent172() -> Int;
    173 GetGameFlag57() -> Bool;
    174 HQMissionMethod() -> Int;
    175 SetBeamMeLocation(Int, Location);
    176 SetCompanyNumber(Soldier, Int);
    177 SetAlwaysAttentive(Npc, Bool);
    178 WinBlazon(Actor);
    179 LoseBlazon(Actor);
    180 SetInvisible(Actor, Bool);
    181 IsInvisible(Actor) -> Bool;
    182 GetGateFlag8c(Gate) -> Bool;
    183 GetGateFlag8f(Gate) -> Bool;
    184 GetGateFlag8e(Gate) -> Bool;
    185 GetGateFlag8d(Gate) -> Bool;
    186 SetGateFlag8c(Gate, Bool);
    187 SetGateFlag8f(Gate, Bool);
    188 SetGateFlag8e(Gate, Bool);
    189 SetGateFlag8d(Gate, Bool);
    190 SetAreaCacheValid(Any, Any, Any);
    191 SetDoorActivation(Bool, Gate);
    192 GetSelfObject() -> Object;
    193 GetScrollStatus(Scroll) -> Int;
    194 SetScrollStatus(Scroll, Int);
    195 GetCampaignValue(Int) -> Int;
    196 SetCampaignCustomValue(Int, Int);
    197 GetNPCCustomValue(Npc, Int) -> Int;
    198 SetNPCCustomValue(Npc, Int, Int);
    199 SetProductionZone(Int, Location, Int);
    200 AddProductionZonePoint(Int, Location);
    201 GetBeamMe(Int) -> Pc;
    202 DisplayPopupText(Text);
    203 RecordDisplayPopupText(Text);
    204 GetNumberOfActorsInSector(Zone) -> Int;
    205 GetActorInSector(Zone, Int) -> Actor;
    206 BitAnd(Int, Int) -> Int;
    207 BitOr(Int, Int) -> Int;
    208 BitXor(Int, Int) -> Int;
    209 HasPCAction(Pc, Action) -> Bool;
    210 HasAnyPCAction(Action) -> Bool;
    211 GetMainPC() -> Pc;
    212 RecordMoveNear(Actor, Location, Style, Int) -> Bool;
    213 ComputeLocationBetween(Location, Location, Float) -> Location;
    214 DeclareAsCombatTrainer(Npc);
    215 GetSpecialItem(Int) -> Object;
    216 GetNumberOfPCs() -> Int;
    217 GetPC(Int) -> Pc;
    218 AddAsSubordinate(Npc, Npc);
    219 RemoveAllSubordinates(Npc);
    220 SwitchToAlertPath(Npc);
    221 IsActorRider(Actor) -> Bool;
    222 IsUnblipped(Actor) -> Bool;
    223 IsBlazonWon(Actor) -> Bool;
    224 CreateRepulsivePoint(Location, Float, Float, Int) -> Repulsor;
    225 SetSightRange(Int);
    226 RecordFreezeAll(Bool);
    227 RemoveRepulsivePoint(Repulsor);
    228 SetEmoticon(Npc, Int, Int);
    229 ConfiscateMoney(Human);
    230 AreAllPCsInside(Zone) -> Bool;
    231 AreAllEnemiesInsideHS(Zone) -> Bool;
    232 AddPCToGang(Pc);
    233 AttachScrollToNPC(Npc, Scroll);
    234 AreAllBlazonsWon() -> Bool;
    235 IsBonusItemPickedUp(Object) -> Bool;
    236 GetRansomMoney() -> Int;
    237 SetRansomMoney(Int);
    238 GetDifficulty() -> Int;
    239 Debrief();
    240 IsActorActive(Actor) -> Bool;
    241 SetProfileExperiences(Int, Int, Int);
    242 SetExperiences(Pc, Int, Int);
    243 RecordUnBlip(Actor) -> Bool;
    244 SetPatchAnimationActive(Patch, Bool);
    245 GetNumberOfLivingPCs() -> Int;
    246 AreAllLivingPCsInside(Zone) -> Bool;
    247 TransformHandleTargetToTakeTarget(Target);
    248 IsPCSelected(Pc) -> Bool;
    249 GetNumberOfSelectedPCs() -> Int;
    250 GetSelectedPC(Int) -> Pc;
    251 PlayJingle6();
    252 MakePCCrouched(Pc);
    253 TestPCActionTable253(Action) -> Bool;
    254 SetPatchFlagC(Patch, Bool);
    255 TestPCActionTable255(Action) -> Bool;
    256 GetPCType(Pc) -> Int;
    257 SelectPC(Pc, Bool);
    258 HasAnyActionSelected(Pc) -> Bool;
    259 GetActionState(Human) -> Int;
    260 SetActionState(Human, Int);
    261 GetCampaignFlag1c0() -> Bool;
    262 ScreenEffect262(Int);
    263 LinkTargetToPatch(Target, Anim);
    264 ForbidNPCRemark(Npc, Int, Bool);
}

pub fn native_sig(index: u16) -> Option<&'static NativeSig> {
    NATIVES.get(index as usize)
}
