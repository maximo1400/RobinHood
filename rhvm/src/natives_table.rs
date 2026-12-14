//! The 265 natives of Game.exe, from the `_SIG` table of `tools/rhscript.py` (which also has their
//! purpose, confidence and addresses): name, arguments, result, and what the thunk leaves in `eax`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
            k => f.write_str(&format!("{k:?}").to_lowercase()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReturnKind {
    Void,
    Kind(ArgKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThunkReturn {
    Void,
    Bool,
    Int,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeSig {
    pub index: u16,
    pub name: &'static str,
    pub args: &'static [ArgKind],
    pub returns: ReturnKind,
    pub thunk_return: ThunkReturn,
}

macro_rules! natives {
    ($($i:literal $name:ident($($arg:ident),*) -> $ret:expr, $thunk:ident;)*) => {
        pub static NATIVES: [NativeSig; 265] = {
            use ArgKind::*;
            use ReturnKind::{Kind as K, Void as V};
            [$(NativeSig { index: $i, name: stringify!($name), args: &[$($arg),*], returns: $ret, thunk_return: ThunkReturn::$thunk }),*]
        };
    };
}

natives! {
    0 InitScriptGlobal(Int, Int) -> V, Void;
    1 SetScriptGlobal(Int, Int) -> V, Void;
    2 GetScriptGlobal(Int) -> K(Int), Int;
    3 GetActor(Int) -> K(Actor), Int;
    4 GetGate(Int) -> K(Gate), Int;
    5 GetPatch(Int) -> K(Patch), Int;
    6 GetLocation(Int) -> K(Location), Int;
    7 GetSoundSource(Int) -> K(Sound), Int;
    8 GetBuilding(Int) -> K(Building), Int;
    9 GetPath(Int) -> K(Path), Int;
    10 GetActorIndex(Actor) -> K(Int), Int;
    11 GetGateIndex(Gate) -> K(Int), Int;
    12 GetPatchIndex(Patch) -> K(Int), Int;
    13 GetLocationIndex(Location) -> K(Int), Int;
    14 GetSoundSourceIndex(Sound) -> K(Int), Int;
    15 GetBuildingIndex(Building) -> K(Int), Int;
    16 GetPathIndex(Path) -> K(Int), Int;
    17 ShowDialogBox(Int) -> V, Void;
    18 CameraScrollTo(Location) -> K(Bool), Bool;
    19 CameraMoveTo(Location, Float) -> K(Bool), Bool;
    20 CameraJumpTo(Location) -> K(Bool), Bool;
    21 SetZoom(Float) -> K(Bool), Bool;
    22 SetScreenFade(Bool) -> K(Bool), Bool;
    23 PostUIEvent24() -> V, Void;
    24 SetMinimapDisplay(Actor, Int) -> V, Void;
    25 ForceEmergencyBox(Zone, Int) -> V, Void;
    26 AddObjective(Text, Bool) -> V, Void;
    27 CompleteObjective(Text) -> V, Void;
    28 SetMissionEndState(Int) -> V, Void;
    29 SetMissionEndFlag() -> V, Void;
    30 BeginSequence() -> K(Bool), Bool;
    31 EndSequence() -> K(Bool), Bool;
    32 IncrementSequenceLevel() -> K(Int), Int;
    33 RecordScrollCameraTo(Location) -> K(Bool), Bool;
    34 RecordJumpCameraTo(Location) -> K(Bool), Bool;
    35 RecordSetZoom(Float) -> K(Bool), Bool;
    36 RecordDisplayMap(Int) -> K(Bool), Bool;
    37 RecordActionAvailable(Pc, Action, Bool) -> K(Bool), Bool;
    38 RecordCharacterAvailable(Pc, Bool) -> K(Bool), Bool;
    39 RecordLockCameraOn(Actor) -> K(Bool), Bool;
    40 RecordClearCameraLock() -> K(Bool), Bool;
    41 RecordPlayDialog(Text) -> K(Bool), Bool;
    42 RecordMoveCameraTo(Location, Int) -> K(Bool), Bool;
    43 RecordSendMessage(Actor, Msg) -> V, Void;
    44 RecordSendMessageWithArguments(Actor, Msg, Int, Int) -> V, Void;
    45 RecordMove(Actor, Location, Style) -> K(Bool), Bool;
    46 RecordEnterGame(Actor, Location, Dir, Style) -> K(Bool), Bool;
    47 RecordMoveAndFace(Actor, Location, Dir, Style) -> K(Bool), Bool;
    48 RecordTurnTo(Actor, Location) -> K(Bool), Bool;
    49 RecordPlayAnim(Actor, AnimId) -> K(Bool), Bool;
    50 RecordPlayAnimLoop(Actor, AnimId) -> K(Bool), Bool;
    51 RecordPlayAnimFreeze(Actor, AnimId) -> K(Bool), Bool;
    52 RecordLockAI(Actor) -> K(Bool), Bool;
    53 RecordUnlockAI(Actor) -> K(Bool), Bool;
    54 RecordLockUser() -> K(Bool), Bool;
    55 RecordUnLockUser() -> K(Bool), Bool;
    56 RecordTimer(Int) -> K(Bool), Bool;
    57 RecordSeekActor(Actor, Actor, Style, Float) -> K(Bool), Bool;
    58 Stub58(Any) -> K(Bool), Bool;
    59 RecordAction(Actor, Action, Int) -> K(Bool), Bool;
    60 RecordReplaceAnim(Actor, AnimId, AnimId) -> K(Bool), Bool;
    61 RecordRestoreAnim(Actor, AnimId) -> K(Bool), Bool;
    62 RecordSpeakPC(Pc, Text, Int) -> K(Bool), Bool;
    63 RecordTakeCorpse(Pc, Actor, Bool) -> K(Bool), Bool;
    64 RecordEnterBuilding(Actor, Location, Style) -> K(Bool), Bool;
    65 RecordLeaveCorpse(Pc) -> K(Bool), Bool;
    66 RecordRestartAnimation(Anim) -> K(Bool), Bool;
    67 RecordStartMobileElement(Int) -> V, Void;
    68 RecordStopMobileElement(Int) -> V, Void;
    69 RecordSpeak(Human, Text) -> K(Bool), Bool;
    70 RecordSeekActorMessage(Actor, Actor, Style, Float, Actor, Msg) -> K(Bool), Bool;
    71 RecordSeekActorMessageWithArguments(Actor, Actor, Style, Float, Actor, Msg, Int, Int) -> K(Bool), Bool;
    72 RecordActiveMobileElement(Int) -> V, Void;
    73 RecordDeactivateMobileElement(Int) -> V, Void;
    74 GetContextActor() -> K(Actor), Int;
    75 GetNumberOfActors() -> K(Int), Int;
    76 IsActorAnimation(Actor) -> K(Bool), Bool;
    77 IsActorObject(Actor) -> K(Bool), Bool;
    78 IsActorCharacter(Actor) -> K(Bool), Bool;
    79 IsActorPC(Actor) -> K(Bool), Bool;
    80 IsActorNPC(Actor) -> K(Bool), Bool;
    81 IsActorSoldier(Actor) -> K(Bool), Bool;
    82 IsActorCivilian(Actor) -> K(Bool), Bool;
    83 IsActorAnimal(Actor) -> K(Bool), Bool;
    84 IsActorCart(Actor) -> K(Bool), Bool;
    85 IsNull(Any) -> K(Bool), Bool;
    86 IsSame(Any, Any) -> K(Bool), Bool;
    87 IsActorDead(Actor) -> K(Bool), Bool;
    88 IsActorKO(Actor) -> K(Bool), Bool;
    89 IsActorTied(Actor) -> K(Bool), Bool;
    90 IsActorHS(Actor) -> K(Bool), Bool;
    91 GetPosture(Human) -> K(Posture), Int;
    92 SetPosture(Human, Posture) -> V, Void;
    93 GetActorDirection(Actor) -> K(Dir), Int;
    94 SetActorDirection(Actor, Dir) -> K(Bool), Bool;
    95 GetActorLocation(Actor) -> K(Location), Int;
    96 SetActorLocation(Actor, Location) -> K(Bool), Bool;
    97 IsCharacterInside(Actor, Zone) -> K(Bool), Bool;
    98 IsActorInBuilding(Actor, Building) -> K(Bool), Bool;
    99 UnBlip(Actor) -> K(Bool), Bool;
    100 GetMovementStyle(Actor) -> K(Bool), Int;
    101 GetAction(Actor) -> K(Action), Int;
    102 InflictPain(Actor, Int, Bool) -> V, Void;
    103 StopActor(Actor) -> K(Bool), Bool;
    104 NPCSees(Npc, Human) -> K(Bool), Bool;
    105 EnableViewCone(Npc) -> V, Void;
    106 GetUIFlag17() -> K(Bool), Bool;
    107 SetUIFlag17(Bool) -> V, Void;
    108 CallFilterAIEvent(Any, Int, Int) -> K(Bool), Bool;
    109 SendMessage(Actor, Msg) -> V, Void;
    110 SendMessageWithArguments(Actor, Msg, Int, Int) -> V, Void;
    111 GetNullActor() -> K(Actor), Int;
    112 Select(Int) -> K(Bool), Bool;
    113 Deactivate(Actor) -> K(Bool), Bool;
    114 Activate(Actor) -> K(Bool), Bool;
    115 SetActionAvailable(Pc, Action, Bool) -> K(Bool), Bool;
    116 SetCharacterAvailable(Pc, Bool) -> K(Bool), Bool;
    117 SetProperty(Actor, Int, Int) -> K(Bool), Bool;
    118 GetProperty(Actor, Int) -> K(Int), Int;
    119 IsAnyCivilianDead() -> K(Bool), Bool;
    120 IsAnySoldierDead() -> K(Bool), Bool;
    121 GetMaxSoldierAlertState() -> K(Int), Int;
    122 GetMaxCivilianAlertState() -> K(Int), Int;
    123 SetAlertState(Npc, Int) -> K(Bool), Bool;
    124 GetAlertState(Npc) -> K(Int), Int;
    125 SetAIState(Npc, Int) -> K(Bool), Bool;
    126 GetAIState(Npc) -> K(Int), Int;
    127 SetAIAttitude(Npc, Int) -> K(Bool), Bool;
    128 GetAttitude(Npc) -> K(Int), Int;
    129 SetAILevel(Npc, Int, Int) -> K(Bool), Bool;
    130 StareAtActor(Npc, Actor, Int) -> V, Void;
    131 StareAtLocation(Npc, Location, Int) -> V, Void;
    132 SetPatrolPath(Npc, Path) -> V, Void;
    133 SetPost(Npc, Location, Dir) -> V, Void;
    134 LockAI(Actor, Bool) -> V, Void;
    135 UnlockAI(Actor) -> V, Void;
    136 ForceBattleDecision(Soldier, Int) -> V, Void;
    137 MakeNoise(Location, Int) -> V, Void;
    138 Freeze(Human, Bool) -> V, Void;
    139 SetEngineFlag4d84(Bool) -> V, Void;
    140 SetPathWalkingStyle(Npc, Style) -> V, Void;
    141 GetRank(Soldier) -> K(Int), Int;
    142 IsAnimationActive(Anim) -> K(Bool), Bool;
    143 SetAnimationState(Anim, Bool) -> K(Bool), Bool;
    144 IsPatchActive(Patch) -> K(Bool), Bool;
    145 ActivatePatch(Patch) -> K(Bool), Bool;
    146 DeactivatePatch(Patch) -> K(Bool), Bool;
    147 StopAllScriptSounds() -> K(Bool), Bool;
    148 RestartAmbientSounds() -> K(Bool), Bool;
    149 PlaySoundSource(Sound) -> K(Bool), Bool;
    150 StopSoundSource(Sound) -> K(Bool), Bool;
    151 DestroySoundSource(Sound) -> K(Bool), Bool;
    152 RemoveActorFromBuilding(Actor) -> K(Bool), Bool;
    153 RemoveActorFromScriptZone(Actor, Zone) -> K(Bool), Bool;
    154 AddActorToScriptZone(Actor, Zone) -> K(Bool), Bool;
    155 Stub155(Any) -> V, Void;
    156 PutActorInBuilding(Actor, Building) -> V, Void;
    157 SetZoneFlag(Zone, Bool) -> V, Void;
    158 GetFirstActorInSector(Zone) -> K(Actor), Int;
    159 GetNullLocation() -> K(Location), Int;
    160 GetDistance(Location, Location) -> K(Int), Int;
    161 Random(Int) -> K(Int), Int;
    162 DebugPrint(Int) -> V, Void;
    163 GetNumberOfGangMembers() -> K(Int), Int;
    164 GetGangMemberPC(Int) -> K(Pc), Int;
    165 AddPCToNextMissionTeam(Pc) -> V, Void;
    166 RemovePCFromNextMissionTeam(Pc) -> V, Void;
    167 GetNumberOfMissionTeamProfiles() -> K(Int), Int;
    168 GetMissionTeamPC(Int) -> K(Pc), Int;
    169 IsPCInMissionTeam(Pc) -> K(Bool), Bool;
    170 IsMissionTeamComplete() -> K(Bool), Bool;
    171 GetCampaignCurrent171() -> K(Int), Int;
    172 GetCampaignCurrent172() -> K(Int), Int;
    173 GetGameFlag57() -> K(Bool), Bool;
    174 HQMissionMethod() -> K(Int), Int;
    175 SetBeamMeLocation(Int, Location) -> V, Void;
    176 SetCompanyNumber(Soldier, Int) -> V, Void;
    177 SetAlwaysAttentive(Npc, Bool) -> V, Void;
    178 WinBlazon(Actor) -> V, Void;
    179 LoseBlazon(Actor) -> V, Void;
    180 SetInvisible(Actor, Bool) -> V, Void;
    181 IsInvisible(Actor) -> K(Bool), Bool;
    182 GetGateFlag8c(Gate) -> K(Bool), Bool;
    183 GetGateFlag8f(Gate) -> K(Bool), Bool;
    184 GetGateFlag8e(Gate) -> K(Bool), Bool;
    185 GetGateFlag8d(Gate) -> K(Bool), Bool;
    186 SetGateFlag8c(Gate, Bool) -> V, Void;
    187 SetGateFlag8f(Gate, Bool) -> V, Void;
    188 SetGateFlag8e(Gate, Bool) -> V, Void;
    189 SetGateFlag8d(Gate, Bool) -> V, Void;
    190 SetObjectFieldB4(Any, Any, Any) -> V, Void;
    191 SetDoorActivation(Bool, Gate) -> V, Void;
    192 GetSelfObject() -> K(Object), Int;
    193 GetScrollStatus(Scroll) -> K(Int), Int;
    194 SetScrollStatus(Scroll, Int) -> V, Void;
    195 GetCampaignValue(Int) -> K(Int), Int;
    196 SetCampaignCustomValue(Int, Int) -> V, Void;
    197 GetNPCCustomValue(Npc, Int) -> K(Int), Int;
    198 SetNPCCustomValue(Npc, Int, Int) -> V, Void;
    199 SetProductionZone(Int, Location, Int) -> V, Void;
    200 AddProductionZonePoint(Int, Location) -> V, Void;
    201 GetBeamMe(Int) -> K(Pc), Int;
    202 DisplayPopupText(Text) -> V, Void;
    203 RecordDisplayPopupText(Text) -> V, Void;
    204 GetNumberOfActorsInSector(Zone) -> K(Int), Int;
    205 GetActorInSector(Zone, Int) -> K(Actor), Int;
    206 BitAnd(Int, Int) -> K(Int), Int;
    207 BitOr(Int, Int) -> K(Int), Int;
    208 BitXor(Int, Int) -> K(Int), Int;
    209 HasPCAction(Pc, Action) -> K(Bool), Bool;
    210 HasAnyPCAction(Action) -> K(Bool), Bool;
    211 GetMainPC() -> K(Pc), Int;
    212 RecordMoveNear(Actor, Location, Style, Int) -> K(Bool), Bool;
    213 ComputeLocationBetween(Location, Location, Float) -> K(Location), Int;
    214 DeclareAsCombatTrainer(Npc) -> V, Void;
    215 GetSpecialItem(Int) -> K(Object), Int;
    216 GetNumberOfPCs() -> K(Int), Int;
    217 GetPC(Int) -> K(Pc), Int;
    218 AddAsSubordinate(Npc, Npc) -> V, Void;
    219 RemoveAllSubordinates(Npc) -> V, Void;
    220 SwitchToAlertPath(Npc) -> V, Void;
    221 IsActorRider(Actor) -> K(Bool), Bool;
    222 IsUnblipped(Actor) -> K(Bool), Bool;
    223 IsBlazonWon(Actor) -> K(Bool), Bool;
    224 CreateRepulsivePoint(Location, Float, Float, Int) -> K(Repulsor), Int;
    225 SetEngineValue4cc0(Int) -> V, Void;
    226 RecordFreezeAll(Bool) -> V, Void;
    227 RemoveRepulsivePoint(Repulsor) -> V, Void;
    228 SetEmoticon(Npc, Int, Int) -> V, Void;
    229 ConfiscateMoney(Human) -> V, Void;
    230 AreAllPCsInside(Zone) -> K(Bool), Bool;
    231 AreAllEnemiesInsideHS(Zone) -> K(Bool), Bool;
    232 AddPCToGang(Pc) -> V, Void;
    233 AttachScrollToNPC(Npc, Scroll) -> V, Void;
    234 AreAllBlazonsWon() -> K(Bool), Bool;
    235 IsBonusItemPickedUp(Object) -> K(Bool), Bool;
    236 GetRansomMoney() -> K(Int), Int;
    237 SetRansomMoney(Int) -> V, Void;
    238 GetScreenValue1c() -> K(Int), Int;
    239 Debrief() -> V, Void;
    240 IsActorActive(Actor) -> K(Bool), Bool;
    241 SetProfileExperiences(Int, Int, Int) -> V, Void;
    242 SetExperiences(Pc, Int, Int) -> V, Void;
    243 RecordUnBlip(Actor) -> K(Bool), Bool;
    244 SetPatchAnimationActive(Patch, Bool) -> V, Void;
    245 GetNumberOfLivingPCs() -> K(Int), Int;
    246 AreAllLivingPCsInside(Zone) -> K(Bool), Bool;
    247 TransformHandleTargetToTakeTarget(Target) -> V, Void;
    248 IsPCSelected(Pc) -> K(Bool), Bool;
    249 GetNumberOfSelectedPCs() -> K(Int), Int;
    250 GetSelectedPC(Int) -> K(Pc), Int;
    251 PlayJingle6() -> V, Void;
    252 MakePCCrouched(Pc) -> V, Void;
    253 TestPCActionTable253(Action) -> K(Bool), Bool;
    254 SetPatchFlagC(Patch, Bool) -> V, Void;
    255 TestPCActionTable255(Action) -> K(Bool), Bool;
    256 GetPCType(Pc) -> K(Int), Int;
    257 SelectPC(Pc, Bool) -> V, Void;
    258 HasAnyActionSelected(Pc) -> K(Bool), Bool;
    259 GetActionState(Human) -> K(Int), Int;
    260 SetActionState(Human, Int) -> V, Void;
    261 GetCampaignFlag1c0() -> K(Bool), Bool;
    262 ScreenEffect262(Int) -> V, Void;
    263 LinkTargetToPatch(Target, Anim) -> V, Void;
    264 ForbidNPCRemark(Npc, Int, Bool) -> V, Void;
}

pub fn native_sig(index: u16) -> Option<&'static NativeSig> {
    NATIVES.get(index as usize)
}

pub fn native_by_name(name: &str) -> Option<&'static NativeSig> {
    NATIVES.iter().find(|n| n.name == name)
}
