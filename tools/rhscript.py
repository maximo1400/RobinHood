#!/usr/bin/env python3
"""rhscript.py - parser / disassembler for Robin Hood: The Legend of Sherwood
compiled mission scripts (.scb, "SBSCRIPT" v1.5).

Usage:
  python3 -I tools/rhscript.py info   FILE.scb
  python3 -I tools/rhscript.py disasm FILE.scb [-o OUT.txt]
  python3 -I tools/rhscript.py verify [DIR_OR_FILES...]     (default: game/DATA/Levels)
  python3 -I tools/rhscript.py natives [--json [-o F]]       (native table)
  python3 -I tools/rhscript.py stats  [DIR_OR_FILES...]      (opcode / native usage)

Format, VM semantics and the native table were recovered from Game.exe
(SCSerialize.cpp / SCQuad.cpp / VMCore.cpp / RHScript.cpp); see notes/scripts.md.
Standard library only.
"""
import glob
import os
import struct
import sys
from collections import Counter

# ---------------------------------------------------------------------------
# Types (SCType, observed in Game.exe SCType::GetTypeName jump table 0x639f58)
TYPES = {0: 'undef', 1: 'bool', 2: 'int', 3: 'float', 4: 'void', 7: 'native'}

# Operand storage classes: top 2 bits of a 16-bit VM operand (observed:
# SCQuad::InitializeVMQuadSymbolWithSCQuadArg 0x63c5e0, VMCore handlers).
#  SCSymbol storage 2 -> 0x0000 'G' VMCore+0x08 block
#  SCSymbol storage 3 -> 0x4000 'H' VMCore+0x1c block (class/object variables)
#  SCSymbol storage 4/5 -> 0x8000 'S' current frame +0x0c block (locals, "volatile")
#  SCSymbol storage 6 -> 0xc000 'T' current frame +0x14 block (temporaries)
STORAGE = {0: 'G', 1: 'H', 2: 'S', 3: 'T'}

# Opcodes. fmt describes the 8 operand bytes of a VM quad:
#   ''   : none
#   'a'  : u16 a
#   'ab' : u16 a, u16 b
#   'abc': u16 a, u16 b, u16 c          (c at +4 of operand area)
#   'aI' : u16 a, (u16 pad), i32 c
#   'aF' : u16 a, (u16 pad), f32 c
#   'I'  : u32 c (in a's position)
#   'nn' : u16 n1, u16 n2  (frame sizes)
OPS = {
    0x00: ('EMPTY', ''),         # error "VMCore::Empty", stops VM
    0x01: ('NOP', ''),
    0x02: ('PARAM', 'a'),        # push 4 bytes of a onto script-call param block
    0x03: ('BEGINFUNC', 'nn'),   # allocate frame: volatile(locals) size, temporary size
    0x04: ('ENDFUNC', ''),       # error "add a Return !!!"
    0x05: ('CALL', 'I'),         # push return pc, jump to quad index
    0x06: ('RETURN', ''),        # pop frame, pc = return address (-1 => end of run)
    0x07: ('RETURNV', 'a'),      # return value a, then as RETURN
    0x08: ('GETPARAM', 'aI'),    # a := param[c]   (c = byte offset into frame param block)
    0x09: ('SETPARAM', 'aI'),    # param[c] := a
    0x0a: ('GETRETURN', 'a'),    # a := return value of last script CALL
    0x0b: ('NATIVEPARAM', 'a'),  # append 4 bytes of a to native arg buffer
    0x0c: ('NATIVECALL', 'I'),   # ret := natives[c](argbuf)
    0x0d: ('NATIVEGETRETURN', 'a'),  # a := ret of last NATIVECALL
    0x0e: ('GOTO', 'I'),
    0x0f: ('IFNZ', 'aI'),        # if a != 0 goto c
    0x10: ('IFZ', 'aI'),         # if a == 0 goto c
    0x11: ('MOVI', 'ab'),        # a := b   (int)
    0x12: ('MOVF', 'ab'),        # a := b   (float)
    0x13: ('LDI', 'aI'),         # a := int constant
    0x14: ('LDF', 'aF'),         # a := float constant
    0x15: ('NEGI', 'ab'),        # a := -b
    0x16: ('NEGF', 'ab'),        # a := -b (float)          [inferred by symmetry]
    0x17: ('FTOI', 'ab'),        # a := (int) b  (__ftol)
    0x18: ('ITOF', 'ab'),        # a := (float) b           [inferred by symmetry]
    0x19: ('ADDI', 'abc'), 0x1a: ('SUBI', 'abc'), 0x1b: ('MULI', 'abc'), 0x1c: ('DIVI', 'abc'),
    0x1d: ('ORI', 'abc'), 0x1e: ('ANDI', 'abc'), 0x1f: ('XORI', 'abc'),
    0x20: ('ADDF', 'abc'), 0x21: ('SUBF', 'abc'), 0x22: ('MULF', 'abc'), 0x23: ('DIVF', 'abc'),
    0x24: ('LEI', 'abc'), 0x25: ('LTI', 'abc'), 0x26: ('GEI', 'abc'), 0x27: ('GTI', 'abc'),
    0x28: ('NEI', 'abc'), 0x29: ('EQI', 'abc'),
    0x2a: ('LEF', 'abc'), 0x2b: ('LTF', 'abc'), 0x2c: ('GEF', 'abc'), 0x2d: ('GTF', 'abc'),
    0x2e: ('NEF', 'abc'), 0x2f: ('EQF', 'abc'),
}
BINOP_SYM = {
    'ADDI': '+', 'SUBI': '-', 'MULI': '*', 'DIVI': '/', 'ORI': '|', 'ANDI': '&', 'XORI': '^',
    'ADDF': '+.', 'SUBF': '-.', 'MULF': '*.', 'DIVF': '/.',
    'LEI': '<=', 'LTI': '<', 'GEI': '>=', 'GTI': '>', 'NEI': '!=', 'EQI': '==',
    'LEF': '<=.', 'LTF': '<.', 'GEF': '>=.', 'GTF': '>.', 'NEF': '!=.', 'EQF': '==.',
}

# ---------------------------------------------------------------------------
# Native functions, one row per index. Registration routine 0x4075c0 (table 0x6c1944).
#  name, src: 'E' = verbatim from an error string, 'I' = inferred
#  args: argument kinds (ARG_KINDS), '-' = none; ret: return kind
#  conf: 'O' observed in code, 'I' inferred, '?' unknown
#  thunk-ret: 'void' (thunk returns 0), 'bool' (and eax,0xff), 'int' (raw eax); thunk and impl addresses
_TABLE = r"""
  0 InitScriptGlobal                     I int,int            void     O void 404a80 577090  Grow the engine script-global vector (engine+0x4c5c) to hold id and store value
  1 SetScriptGlobal                      I int,int            void     O void 404ab0 5770b0  Store value in script global [id]
  2 GetScriptGlobal                      I int                int      O int  404ae0 577100  Read script global [id]
  3 GetActor                             I int                actor    O int  404b00 571590  Actor handle by level index (0x6c0f34 list, then engine+0x497c)
  4 GetGate                              I int                gate     O int  404b20 5716a0  Gate/door handle by level index
  5 GetPatch                             I int                patch    O int  404b40 571700  Patch handle by level index
  6 GetLocation                          I int                location O int  404b60 5714f0  Location (point/zone) handle by level index
  7 GetSoundSource                       I int                sound    O int  404b80 5755f0  Sound-source handle by level index
  8 GetBuilding                          I int                building I int  404ba0 571760  Building handle by index (level+0x40c4)
  9 GetPath                              I int                path     I int  404bc0 571780  Patrol path handle by index (0x6c0b9c+8)
 10 GetActorIndex                        I actor              int      O int  404be0 579bd0  Reverse lookup: level index of actor, -1 if none
 11 GetGateIndex                         I gate               int      O int  404c00 579c90  Reverse lookup of a gate, -1 if none
 12 GetPatchIndex                        I patch              int      O int  404c20 579d00  Reverse lookup of a patch, -1 if none
 13 GetLocationIndex                     I location           int      O int  404c40 579d70  Reverse lookup of a location (level+0x40e4), -1 if none
 14 GetSoundSourceIndex                  E sound              int      O int  404c60 579de0  Reverse lookup of a sound source, -1 if none
 15 GetBuildingIndex                     I building           int      O int  404c80 579e80  Reverse lookup of a building, -1 if none
 16 GetPathIndex                         I path               int      O int  404ca0 579ef0  Reverse lookup of a path, -1 if none
 17 ShowDialogBox                        I int                void     O void 404cc0 5714a0  Modal .red dialogue menu (RHMenuDialogue, FUN_0052b070)
 18 CameraScrollTo                       I location           bool     O bool 404cf0 571270  Scroll camera to location (speed 2.0); error on NULL
 19 CameraMoveTo                         I location,float     bool     O bool 404d20 571330  Move camera to location at given speed
 20 CameraJumpTo                         I location           bool     O bool 404d50 5713f0  Jump camera to location ("Trying to move the camera to NULL")
 21 SetZoom                              I float              bool     O bool 404d80 571200  Set map zoom (0.5 / 1.0 / 2.0)
 22 ShowMinimap                          I bool               bool     O bool 404db0 5714b0  Shows (1) or hides (0) the minimap with its slide, FUN_0054b150(p,0) on 0x6c0c50; returns 1. The immediate form of RecordDisplayMap
 23 OpenCheatConsole                     I -                  void     O void 404de0 576170  game+0xdc 0x5ef380(1), then posts option message 0x24, whose listener (0x512876) opens the cheat console FUN_005138b0 like F11; engine has no console
 24 SetMinimapDisplay                    I actor,int          void     O void 404df0 5788a0  Minimap dot code for actor (0,1,100-102,111,200-202,222,300-302,333,500,666)
 25 ForceEmergencyBox                    I zone,int           void     O void 404e20 578c70  Zone must be a sector without a name (+0xb8); 0x57ff70 sets flags +0x30 = 0x20000 and +0xf0 = n. Losing bit 8 takes it off the tracker 0x46ea20, so its member list freezes
 26 AddObjective                         I text,bool          void     I void 404e50 5785b0  Add mission objective (text id, primary flag) to engine+0x42f4
 27 CompleteObjective                    I text               void     I void 404e80 5785d0  Mark objective done (FUN_005a2df0)
 28 SetMissionEndState                   I int                void     I void 404eb0 570a30  Mission result 0 running / 1 / 2 (0x6c0fa8+0x4a58); used by CheckVictoryCondition
 29 SetMissionEndFlag                    I -                  void     O void 404ee0 578c60  engine+0x4a56 = 1: run CheckVictoryCondition on this tick
 30 BeginSequence                        I -                  bool     O bool 404ef0 570f00  Open a recorded sequence (error text says "Script error in Start")
 31 EndSequence                          I -                  bool     O bool 404f00 571020  Close and launch the current sequence (error text "Script Error in Thanx")
 32 IncrementSequenceLevel               I -                  int      O int  404f10 571100  Increment sequence nesting level, returns it
 33 RecordScrollCameraTo                 E location           bool     O bool 404f20 572ab0  Sequence: scroll camera to location
 34 RecordJumpCameraTo                   E location           bool     O bool 404f50 572ba0  Sequence: jump camera to location
 35 RecordSetZoom                        E float              bool     O bool 404f80 572d50  Sequence: set zoom
 36 RecordDisplayMap                     E int                bool     O bool 404fb0 572e40  Sequence: show/hide map
 37 RecordActionAvailable                E pc,action,bool     bool     O bool 404fe0 577d30  Sequence: enable/disable a PC action
 38 RecordCharacterAvailable             E pc,bool            bool     O bool 405020 577e70  Sequence: enable/disable a PC
 39 RecordLockCameraOn                   E actor              bool     O bool 405050 577f30  Sequence: lock camera on actor
 40 RecordClearCameraLock                E -                  bool     O bool 405080 577fe0  Sequence: clear camera lock
 41 RecordPlayDialog                     E text               bool     O bool 405090 572a20  Sequence: play dialog id
 42 RecordMoveCameraTo                   E location,int       bool     O bool 4050c0 572c70  Sequence: move camera to location at speed
 43 RecordSendMessage                    E actor,msg          void     O void 4050f0 578cb0  Sequence: send message (actor NULL = StartUp)
 44 RecordSendMessageWithArguments       E actor,msg,int,int  void     O void 405120 578e50  Sequence: send message with two args
 45 RecordMove                           E actor,location,style bool     O bool 405150 5740b0  Sequence: move actor to location (0 walk, 1 run, 2 ?)
 46 RecordEnterGame                      E actor,location,dir,style bool     O bool 405180 577650  Sequence: actor enters map at location
 47 RecordMoveAndFace                    I actor,location,dir,style bool     I bool 4051c0 5779a0  Sequence: move to location then face direction (no name string)
 48 RecordTurnTo                         E actor,location     bool     O bool 405200 574e70  Sequence: turn actor towards location
 49 RecordPlayAnim                       E actor,anim_id      bool     O bool 405230 573190  Sequence: play animation once
 50 RecordPlayAnimLoop                   E actor,anim_id      bool     O bool 405260 573280  Sequence: loop animation
 51 RecordPlayAnimFreeze                 E actor,anim_id      bool     O bool 405290 573370  Sequence: play animation and hold last frame
 52 RecordLockAI                         E actor              bool     O bool 4052c0 575120  Sequence: lock AI of actor
 53 RecordUnlockAI                       E actor              bool     O bool 4052f0 5751d0  Sequence: unlock AI of actor
 54 RecordLockUser                       E -                  bool     O bool 405320 5753d0  Sequence: lock player input
 55 RecordUnLockUser                     E -                  bool     O bool 405330 575470  Sequence: unlock player input
 56 RecordTimer                          E int                bool     O bool 405340 575350  Sequence: wait N ticks
 57 RecordSeekActor                      E actor,actor,style,float bool     O bool 405370 573d10  Sequence: actor walks/runs to within distance of target
 58 Stub58                               I any                bool     O bool 4053b0 6390a0  Stub: returns 0
 59 RecordAction                         E actor,action,int   bool     O bool 4053e0 573450  Sequence: actor performs action (arg e.g. antagonist index)
 60 RecordReplaceAnim                    E actor,anim_id,anim_id bool     O bool 405410 574f80  Sequence: replace one animation by another
 61 RecordRestoreAnim                    E actor,anim_id      bool     O bool 405440 575050  Sequence: restore replaced animation
 62 RecordSpeakPC                        E pc,text,int        bool     O bool 405470 5730b0  Sequence: PC speech
 63 RecordTakeCorpse                     E pc,actor,bool      bool     O bool 4054a0 574a70  Sequence: PC picks up body (run flag)
 64 RecordEnterBuilding                  I actor,location,style bool     I bool 4054d0 574860  Sequence: enter building via door within 300 px of location
 65 RecordLeaveCorpse                    E pc                 bool     O bool 405500 574db0  Sequence: PC drops carried body
 66 RecordRestartAnimation               I anim               bool     I bool 405530 570dd0  Sequence: restart/stop background animation (FUN_005bd5b0(0); SetAnimationState error text)
 67 RecordStartMobileElement             E int                void     O void 405560 5783b0  Sequence: start mobile element
 68 RecordStopMobileElement              E int                void     O void 405590 578430  Sequence: stop mobile element
 69 RecordSpeak                          E human,text         bool     O bool 4055c0 572ef0  Sequence: NPC/PC speech id (<120)
 70 RecordSeekActorMessage               E actor,actor,style,float,actor,msg bool     O bool 4055f0 573da0  Sequence: seek target then send message to msgTarget
 71 RecordSeekActorMessageWithArguments  E actor,actor,style,float,actor,msg,int,int bool     O bool 405630 573f00  Same, message >= 1000 with two args
 72 RecordActiveMobileElement            E int                void     O void 405680 5784b0  Sequence: activate mobile element
 73 RecordDeactivateMobileElement        E int                void     O void 4056b0 578530  Sequence: deactivate mobile element
 74 GetContextActor                      I -                  actor    O int  4056e0 578050  Returns *0x6c100c: actor the current handler is about (zone enterer, activated object, ...)
 75 GetNumberOfActors                    I -                  int      O int  4056f0 5714d0  Number of level actors
 76 IsActorAnimation                     I actor              bool     O bool 405700 570a70  actor type&3 == 1 (background animation)
 77 IsActorObject                        E actor              bool     O bool 405730 570ae0  type&3 == 3
 78 IsActorCharacter                     E actor              bool     O bool 405760 570a90  type&3 == 0
 79 IsActorPC                            E actor              bool     O bool 405790 570b80  type&0xf == 0xc
 80 IsActorNPC                           E actor              bool     O bool 4057c0 570c10  type&0xf == 4
 81 IsActorSoldier                       E actor              bool     O bool 4057f0 570c60  type&0x1f == 0x14
 82 IsActorCivilian                      E actor              bool     O bool 405820 570cb0  type&0x1f == 4
 83 IsActorAnimal                        E actor              bool     O bool 405850 570bd0  character with type&7 == 0
 84 IsActorCart                          E actor              bool     O bool 405880 570b30  type&3 == 2
 85 IsNull                               I any                bool     O bool 4058b0 570a50  handle == 0
 86 IsSame                               I any,any            bool     O bool 4058e0 570a60  handle == handle
 87 IsActorDead                          E actor              bool     O bool 405910 579a70  vfunc +0x48
 88 IsActorKO                            E actor              bool     O bool 405940 579ac0  knocked out
 89 IsActorTied                          E actor              bool     O bool 405970 579b10  state 0x12
 90 IsActorHS                            E actor              bool     O bool 4059a0 579b60  dead, tied or KO ("hors service")
 91 GetPosture                           I human              posture  O int  4059d0 5762d0  Posture code (0,2,4..16,666)
 92 SetPosture                           I human,posture      void     I void 4059f0 5763e0  Set posture
 93 GetActorDirection                    I actor              dir      O int  405a20 571a70  Facing 0..15
 94 SetActorDirection                    I actor,dir          bool     O bool 405a40 571ab0  Set facing
 95 GetActorLocation                     E actor              location O int  405a70 5717a0  Allocates a temporary location at the actor position
 96 SetActorLocation                     I actor,location     bool     O bool 405a90 5718d0  Teleport actor (NULL location = remove from map)
 97 IsCharacterInside                    I actor,zone         bool     O bool 405ac0 571de0  Actor is inside zone
 98 IsActorInBuilding                    I actor,building     bool     I bool 405af0 577cf0  Actor inside building (0 = any interior)
 99 UnBlip                               E actor              bool     O bool 405b20 570e70  Clear blipped flag (actor+8)
100 GetMovementStyle                     E actor              bool     O int  405b50 571550  Returns (style == 3)
101 GetAction                            E actor              action   O int  405b70 578060  Current action of actor
102 InflictPain                          I actor,int,bool     void     I void 405b90 577500  Damage actor by amount
103 StopActor                            I actor              bool     O bool 405bc0 571b30  Stop current movement/orders
104 NPCSees                              I npc,human          bool     O bool 405bf0 578160  NPC can see character: FUN_00489e80, visibility FUN_00489680 > 0
105 EnableViewCone                       I npc                void     O void 405c20 5786b0  Sets game+0xd4, the NPC whose view cone is drawn (with debug flag 0x6c068d: kills him instead)
106 GetDisplayOutlines                   I -                  bool     O bool 405c50 578820  Reads options+0x17, the Display outlines option
107 SetDisplayOutlines                   I bool               void     O void 405c60 578830  If different, posts option message 0x27, which toggles options+0x17 (the CapsLock key)
108 CallFilterAIEvent                    I any,int,int        bool     O bool 405c90 578690  Runs the actor's script handler FilterAIEvent(arg2,arg3) (FUN_004032a0 on actor+0x108); result != 0
109 SendMessage                          I actor,msg          void     O void 405cc0 578d80  Call ProcessMessage(msg,0,0) on actor script (NULL = StartUp)
110 SendMessageWithArguments             I actor,msg,int,int  void     O void 405cf0 578f20  ProcessMessage(msg,a1,a2)
111 GetNullActor                         I -                  actor    O int  405d20 579a20  Returns 0 (shared thunk with #159)
112 Select                               E int                bool     O bool 405d30 578710  Select PCs by mask (31 all, 0 none) ("For the method Select")
113 Deactivate                           I actor              bool     O bool 405d60 575640  Deactivate actor (actor+0x12)
114 Activate                             E actor              bool     O bool 405d90 5756f0  Activate actor
115 SetActionAvailable                   I pc,action,bool     bool     O bool 405dc0 575760  Enable/disable PC action 0..5
116 SetCharacterAvailable                I pc,bool            bool     O bool 405e00 575870  Enable/disable PC
117 SetProperty                          I actor,int,int      bool     O bool 405e30 572300  Property 0 arrows, 1 money, 2 life, 3 concussion, ...
118 GetProperty                          I actor,int          int      O int  405e60 571fb0  Read property
119 IsAnyCivilianDead                    I -                  bool     O bool 405e90 5761f0
120 IsAnySoldierDead                     I -                  bool     O bool 405ea0 576260
121 GetMaxSoldierAlertState              I -                  int      O int  405eb0 576a30  0..2
122 GetMaxCivilianAlertState             I -                  int      I int  405ec0 576af0  0..2
123 SetAlertState                        I npc,int            bool     O bool 405ed0 575af0  0 calm, 1 suspicious, 2 alert
124 GetAlertState                        I npc                int      O int  405f00 575bf0
125 SetAIState                           I npc,int            bool     O bool 405f20 575c80  AI state (1,3,7,...)
126 GetAIState                           I npc                int      O int  405f50 575e20
127 SetAIAttitude                        E npc,int            bool     O bool 405f70 575ee0  Obsolete: only raises an error
128 GetAttitude                          I npc                int      O int  405fa0 575f00
129 SetAILevel                           I npc,int,int        bool     O bool 405fc0 575f70  No-op
130 StareAtActor                         I npc,actor,int      void     O void 405ff0 575fc0  NPC stares at actor for duration
131 StareAtLocation                      I npc,location,int   void     O void 406020 5760b0  NPC stares at location
132 SetPatrolPath                        I npc,path           void     O void 406050 576c50
133 SetPost                              I npc,location,dir   void     O void 406080 576cc0  Guard post and facing
134 LockAI                               I actor,bool         void     O void 4060b0 576d80
135 UnlockAI                             I actor              void     O void 4060e0 576e00
136 ForceBattleDecision                  I soldier,int        void     O void 406110 576eb0  Soldier +0xa14 = n+3 (n 0..16, 99 = 0, +100 = flag in +0xa18); nothing reads +0xa14/+0xa18
137 MakeNoise                            E location,int       void     O void 406140 571160  Noise at location (0/1 loudness)
138 Freeze                               I human,bool         void     O void 406170 576bb0
139 SetActorsFrozen                      I bool               void     O void 4061a0 576c30  engine+0x4d84: skips actor AI and sight updates and sprite animation while set
140 SetPathWalkingStyle                  I npc,style          void     O void 4061d0 5780d0  0 walk / 1 run
141 GetRank                              I soldier            int      O int  406200 579a30  Soldier AI role: [+0xa1c]+0x58
142 IsAnimationActive                    E anim               bool     O bool 406220 570d00
143 SetAnimationState                    E anim,bool          bool     O bool 406250 570d80
144 IsPatchActive                        I patch              bool     O bool 406280 570e20  First byte of patch
145 ActivatePatch                        I patch              bool     O bool 4062b0 570e30  FUN_00550150, plays sound 0x95
146 DeactivatePatch                      I patch              bool     O bool 4062e0 570e50  Plays sound 0x94
147 StopAllScriptSounds                  I -                  bool     I bool 406310 575510
148 RestartAmbientSounds                 I -                  bool     I bool 406320 575530
149 PlaySoundSource                      I sound              bool     I bool 406330 575560
150 StopSoundSource                      I sound              bool     I bool 406360 575590
151 DestroySoundSource                   I sound              bool     I bool 406390 5755c0
152 RemoveActorFromBuilding              I actor              bool     O bool 4063c0 577150
153 RemoveActorFromScriptZone            I actor,zone         bool     O bool 4063f0 577220  Takes an actor that is inside a script zone (+0xbc==2) out of its member list and runs ExitZone if the zone is named (0x57fdb0)
154 AddActorToScriptZone                 I actor,zone         bool     O bool 406420 577390  Wants the actor already inside; warns "entering a script sector twice" and runs EnterZone again (0x57fcc0)
155 Stub155                              I any                void     O void 406450 578c50  No-op
156 PutActorInBuilding                   I actor,building     void     O void 406480 5781f0
157 SetSectorActive                      I zone,bool          void     O void 4064b0 5782a0  Sets zone+0x34 and byte +8 of its grid entries; only the grid queries 0x4e89d0/0x4e8fc0 read them
158 GetFirstActorInSector                I zone               actor    O int  4064e0 571ea0  First actor inside zone (0 if empty)
159 GetNullLocation                      I -                  location O int  405d20 579a20  Returns 0 (shared thunk with #111)
160 GetDistance                          E location,location  int      O int  406500 571b80
161 Random                               I int                int      O int  406530 578680  0..n-1
162 DebugPrint                           I int                void     I void 406550 579f10  printf("%d\n")
163 GetNumberOfGangMembers               I -                  int      O int  406580 5791d0
164 GetGangMemberPC                      I int                pc       O int  406590 5791f0  FUN_004e3020
165 AddPCToNextMissionTeam               I pc                 void     O void 4065b0 579210
166 RemovePCFromNextMissionTeam          I pc                 void     O void 4065e0 579280
167 GetNumberOfMissionTeamProfiles       I -                  int      O int  406610 5792d0
168 GetMissionTeamPC                     I int                pc       O int  406620 579350
169 IsPCInMissionTeam                    I pc                 bool     O bool 406640 5793a0
170 IsMissionTeamComplete                I -                  bool     I bool 406670 5793e0  FUN_00453cd0
171 GetPreviousMission                   I -                  int      O int  406680 5793f0  Two-letter id of the previous mission (campaign+0x174), 0 = none
172 GetChosenMission                     I -                  int      O int  406690 579410  Two-letter id of the mission chosen on the map (campaign+0x17c), 0 = none
173 IsSelectingTeam                      I -                  bool     O bool 4066a0 5795b0  Game object +0x57: the map's "Select team" mode
174 HQMissionMethod                      I -                  int      O int  4066b0 579300  HQ only: deployment count of the chosen mission (+0x72), 5 if none
175 SetBeamMeLocation                    I int,location       void     I void 4066c0 579000  Pairs with GetBeamMe
176 SetCompanyNumber                     I soldier,int        void     O void 4066f0 5790b0  Soldier +0xa20 = company; its one reader 0x430737 compares it with AI+0x338, always 0
177 SetAlwaysAttentive                   E npc,bool           void     O void 406720 5790f0
178 WinBlazon                            E actor              void     O void 406750 5795c0
179 LoseBlazon                           E actor              void     O void 406780 5796d0
180 SetInvisible                         E actor,bool         void     O void 4067b0 579760
181 IsInvisible                          E actor              bool     O bool 4067e0 5797c0
182 GetGateFlag8c                        I gate               bool     I bool 406810 579810  gate+0x8c (locked?)
183 GetGateFlag8f                        I gate               bool     I bool 406840 579820  gate+0x8f
184 GetGateFlag8e                        I gate               bool     I bool 406870 579830  gate+0x8e
185 GetGateFlag8d                        I gate               bool     I bool 4068a0 579840  gate+0x8d
186 SetGateFlag8c                        I gate,bool          void     I void 4068d0 579850  gate+0x8c (used by LockDoor helpers)
187 SetGateFlag8f                        I gate,bool          void     I void 406900 579870  gate+0x8f
188 SetGateFlag8e                        I gate,bool          void     I void 406930 579880  gate+0x8e
189 SetGateFlag8d                        I gate,bool          void     I void 406960 5798a0  gate+0x8d
190 SetAreaCacheValid                    I any,any,any        void     I void 406990 5786f0  obj+0xb4 = 1 via 0x57dea0, args 2 and 3 unused; on a walk area the valid flag of its third list cache
191 SetDoorActivation                    I bool,gate          void     O void 4069c0 5787f0  "Door for activation not found"
192 GetSelfObject                        I -                  object   O int  4069f0 5798c0  *0x6c09ec (current object; used as scroll)
193 GetScrollStatus                      E scroll             int      O int  406a00 5798f0  0..3
194 SetScrollStatus                      E scroll,int         void     O void 406a20 579950  0..3
195 GetCampaignValue                     I int                int      O int  406a50 579430  id 0..19
196 SetCampaignCustomValue               I int,int            void     O void 406a70 579470
197 GetNPCCustomValue                    I npc,int            int      O int  406aa0 5794b0  slot 0..9
198 SetNPCCustomValue                    I npc,int,int        void     O void 406ad0 579520
199 SetProductionZone                    I int,location,int   void     I void 406b00 5799d0  Sherwood InitializeProductionZones
200 AddProductionZonePoint               I int,location       void     I void 406b30 579a00
201 GetBeamMe                            I int                pc       I int  406b60 571610
202 DisplayPopupText                     I text               void     I void 406b80 579f30  Immediate version of #203
203 RecordDisplayPopupText               E text               void     O void 406bb0 579fa0
204 GetNumberOfActorsInSector            E zone               int      O int  406be0 57a060
205 GetActorInSector                     E zone,int           actor    O int  406c00 57a0a0
206 BitAnd                               I int,int            int      O int  406c30 57a280
207 BitOr                                I int,int            int      O int  406c60 57a290
208 BitXor                               I int,int            int      O int  406c90 57a2a0
209 HasPCAction                          E pc,action          bool     O bool 406cc0 57a2b0
210 HasAnyPCAction                       E action             bool     O bool 406cf0 57a4c0
211 GetMainPC                            I -                  pc       I int  406d20 57a8e0  First PC whose vfunc+0x168 is true
212 RecordMoveNear                       I actor,location,style,int bool     I bool 406d30 5743a0  Sequence: move to within distance of location
213 ComputeLocationBetween               E location,location,float location O int  406d70 571c60  Interpolated location (t)
214 DeclareAsCombatTrainer               E npc                void     O void 406da0 579160
215 GetSpecialItem                       I int                object   I int  406dd0 57a950  Object with subtype 0x1a+i (0..6)
216 GetNumberOfPCs                       I -                  int      O int  406df0 57aa20
217 GetPC                                I int                pc       O int  406e00 57aa50
218 AddAsSubordinate                     E npc,npc            void     O void 406e20 57aa70  chief, subordinate
219 RemoveAllSubordinates                E npc                void     O void 406e50 57acc0
220 SwitchToAlertPath                    E npc                void     O void 406e80 57ad30
221 IsActorRider                         E actor              bool     O bool 406eb0 57ad90
222 IsUnblipped                          E actor              bool     O bool 406ee0 570ec0
223 IsBlazonWon                          I actor              bool     I bool 406f10 579730  Error text mentions LoseBlazon
224 CreateRepulsivePoint                 I location,float,float,int repulsor I int  406f40 57adf0
225 SetSightRange                        I int                void     O void 406f70 57ae60  game+0x4cc0 = n; every NPC gets 0x48ebe0: +0x6c0 = +0x6c2 = n (sight range, 400 day / 300 night)
226 RecordFreezeAll                      E bool               void     O void 406fa0 577df0
227 RemoveRepulsivePoint                 I repulsor           void     I void 406fd0 57ae40  FUN_004eca10
228 SetEmoticon                          I npc,int,int        void     O void 407000 57aed0  type, duration
229 ConfiscateMoney                      I human              void     O void 407030 5729a0
230 AreAllPCsInside                      I zone               bool     O bool 407060 571e30
231 AreAllEnemiesInsideHS                E zone               bool     O bool 407090 571ef0
232 AddPCToGang                          I pc                 void     I void 4070c0 57afe0
233 AttachScrollToNPC                    I npc,scroll         void     O void 4070f0 5785f0  NULL scroll detaches
234 AreAllBlazonsWon                     I -                  bool     I bool 407120 579690
235 IsBonusItemPickedUp                  E object             bool     O bool 407130 57b080
236 GetRansomMoney                       E -                  int      O int  407160 57b0f0
237 SetRansomMoney                       E int                void     O void 407170 57b120
238 GetDifficulty                        I -                  int      O int  4071a0 57b150  Current profile ([0x6c0e48+0x28]) +0x1c, the difficulty
239 Debrief                              I -                  void     O void 4071b0 57b160  Invokes script handler "Debrief"
240 IsActorActive                        E actor              bool     O bool 4071c0 570d40
241 SetProfileExperiences                I int,int,int        void     I void 4071f0 57b2b0  Profile variant of #242
242 SetExperiences                       E pc,int,int         void     O void 407220 57b2f0
243 RecordUnBlip                         E actor              bool     O bool 407250 575290
244 SetPatchAnimationActive              I patch,bool         void     I void 407280 57b350  patch+0x18 -> +0x12
245 GetNumberOfLivingPCs                 I -                  int      I int  4072b0 57b370
246 AreAllLivingPCsInside                I zone               bool     I bool 4072c0 57b3d0
247 TransformHandleTargetToTakeTarget    E target             void     O void 4072f0 57b450
248 IsPCSelected                         E pc                 bool     O bool 407320 57b4f0
249 GetNumberOfSelectedPCs               I -                  int      I int  407350 57b5e0
250 GetSelectedPC                        E int                pc       O int  407360 57b5f0
251 PlayJingle6                          I -                  void     I void 407380 57b780  FUN_005a88e0(6)
252 MakePCCrouched                       E pc                 void     O void 407390 57b7a0
253 TestPCActionTable253                 I action             bool     O bool 4073c0 57b800  Some present PC has the action and it is enabled
254 SetPatchFlagC                        I patch,bool         void     O void 4073f0 57ba50  Sets patch+0xc (saved; no reader found)
255 TestPCActionTable255                 I action             bool     O bool 407420 57a6d0  All present PCs have the action
256 GetPCType                            I pc                 int      O int  407450 57ba60  Compares profile names (RobinTown, ...)
257 SelectPC                             I pc,bool            void     O void 407470 57bdb0  NULL allowed
258 HasAnyActionSelected                 E pc                 bool     O bool 4074a0 57bed0
259 GetActionState                       I human              int      O int  4074d0 5766f0
260 SetActionState                       I human,int          void     I void 4074f0 576830
261 HasLostMemberReturned                I -                  bool     O bool 407520 57bfe0  campaign+0x1c0: #241 brought a lost band member back
262 FadeOutAndIn                         I int                void     O void 407530 57bff0  Blocking fade to black over n frames, then back over n frames
263 LinkTargetToPatch                    E target,anim        void     O void 407560 57c500
264 ForbidNPCRemark                      I npc,int,bool       void     O void 407590 573010  remark id < 120
"""
_NAT, _SIG = {}, {}
for _row in _TABLE.strip().split('\n'):
    _i, _name, _src, _args, _ret, _conf, _tret, _thunk, _impl, *_desc = _row.split(None, 9)
    _args = '' if _args == '-' else _args
    _nargs = len(_args.split(',')) if _args else 0
    _NAT[int(_i)] = (_nargs, _tret, int(_thunk, 16), int(_impl, 16))
    _SIG[int(_i)] = (_name, _src, _args, _ret, _conf, _desc[0] if _desc else '')
ARG_KINDS = {
    'int': 'plain integer', 'bool': '0/1 flag', 'float': 'IEEE float (raw 4 bytes)',
    'actor': 'any actor handle (character/animation/cart/object; type at actor+4)',
    'pc': 'player-character actor', 'npc': 'NPC actor', 'human': 'human character (PC or NPC)',
    'soldier': 'soldier NPC', 'object': 'object actor', 'scroll': 'scroll object (subtype 0xc)',
    'target': 'target actor', 'anim': 'background animation/FX actor (type&3 == 1)',
    'gate': 'gate/door handle (#4)', 'patch': 'patch handle (#5)', 'location': 'location handle (#6)',
    'zone': 'sector/script-zone location (location with +0xbc == 2)', 'sound': 'sound source (#7)',
    'building': 'building handle (#8)', 'path': 'patrol path handle (#9)',
    'text': 'text/objective/dialog id', 'msg': 'script message id (ProcessMessage arg 1)',
    'anim_id': 'character animation id', 'action': 'PC action id', 'dir': 'direction 0..15 (-1 keep)',
    'posture': 'posture code', 'style': 'movement style (0 walk, 1 run, ...)',
    'repulsor': 'repulsive-point handle (#224)', 'any': 'value of unknown kind',
}


def native_name(i):
    e = _SIG.get(i)
    if not e:
        return 'native_%d' % i
    return e[0]


def native_args(i):
    e = _SIG.get(i)
    return [a for a in e[2].split(',') if a] if e else []


# ---------------------------------------------------------------------------
# Engine-called script handlers (looked up by name, strings 0x6a6ba0-0x6a6d00 + "Debrief").
# name -> (params, returns, description). Params/returns observed from the engine wrappers'
# FUN_006392e0 pushes and from compiled headers; meanings [O] unless marked [I].
HANDLERS = {
    'Initialize': ('StartUp 1 int / objects 0', 'StartUp & some objects: int (ignored?)',
                   'level load, once per script instance (callers 0x46e94a, 0x4a1418, 0x4bbef9, 0x4c3779 ...)'),
    'PostInitialize': ('0', 'no', 'StartUp, after all Initialize calls (0x510074)'),
    'Hourglass': ('StartUp 1 / objects 0', 'StartUp int', 'periodic timer tick (StartUp 0x4c71af, objects 0x4b9f79)'),
    'CheckVictoryCondition': ('1', 'int', 'StartUp, polled right after Hourglass (0x4c71e6); sets #28'),
    'Finalize': ('1', 'no', 'StartUp, mission end (0x4c7036, 0x4c70c5)'),
    'ProcessMessage': ('3: msg, arg1, arg2', 'no', 'order 0xf from SendMessage/RecordSendMessage* (0x467861; StartUp 0x4caa03)'),
    'ActionChange': ('2', 'no', 'PC action changed (0x4644f4) [I]'),
    'FilterAIEvent': ('2', 'int', 'NPC AI event filter, return decides (0x40ddc4, 0x4108bc, 0x434fc7, native #108)'),
    'EnterZone': ('1: actor', 'int (ignored [I])', 'actor enters scripted sector (sector+0xb8), 0x57fd56; context actor = enterer'),
    'ExitZone': ('1: actor', 'int', 'actor leaves scripted sector, 0x57fea2'),
    'ReachPoint': ('1', 'int', 'actor reached a point (0x4105e7, 0x4ac036)'),
    'IsTaken': ('1', 'int', 'object taken (0x4ba521)'),
    'ActivatedByArrow': ('1: acting actor', 'bool (ignored)', 'order 0x93; context actor = object'),
    'ActivatedBySword': ('1: acting actor', 'bool (ignored)', 'order 0x94'),
    'ActivatedByHand': ('1: acting actor', 'bool (ignored)', 'order 0x95'),
    'ActivatedByLever': ('1: acting actor', 'bool (ignored)', 'order 0x96'),
    'ActivatedBySearch': ('1: acting actor', 'bool (ignored)', 'order 0x97'),
    'ActivatedByStone': ('1: acting actor', 'bool (ignored)', 'order 0x98'),
    'ActivatedByApple': ('1: acting actor', 'bool (ignored)', 'order 0x99'),
    'ActivatedByHeal': ('1: acting actor', 'bool (ignored)', 'order 0x9a'),
    'ActivatedByMoney': ('1: acting actor', 'bool (ignored)', 'order 0x9b'),
    'ActivatedByListenable': ('1: acting actor', 'bool', '0x4bc3f9'),
    'Debrief': ('?', '?', 'called only by native #239 Debrief'),
}


class ParseError(Exception):
    pass


class Reader:
    def __init__(self, data):
        self.d = data
        self.p = 0

    def need(self, n):
        if self.p + n > len(self.d):
            raise ParseError('truncated at 0x%x (need %d)' % (self.p, n))

    def u8(self):
        self.need(1)
        v = self.d[self.p]
        self.p += 1
        return v

    def u32(self):
        self.need(4)
        v = struct.unpack_from('<I', self.d, self.p)[0]
        self.p += 4
        return v

    def f32(self):
        self.need(4)
        v = struct.unpack_from('<f', self.d, self.p)[0]
        self.p += 4
        return v

    def raw(self, n):
        self.need(n)
        v = self.d[self.p:self.p + n]
        self.p += n
        return v

    def str32(self):
        return self.raw(self.u32()).decode('latin-1')

    def str8(self):
        return self.raw(self.u8()).decode('latin-1')


class Var:
    def __init__(self, typ, typename, name, offset):
        self.type, self.typename, self.name, self.offset = typ, typename, name, offset

    def typestr(self):
        return self.typename if self.typename else TYPES.get(self.type, 't%d' % self.type)


class Func:
    def __init__(self, name, start, f1, f2, f3, f4, f5):
        self.name, self.start = name, start
        # f2 = return-value size (0/4), f3 = param block bytes = 4*nparams + f2 [O, all CALL
        # sites]; f1 = nparams+1 (min 2) for every function a script CALLs [I]; f4/f5 =
        # BEGINFUNC locals/temps sizes [O].
        self.f1, self.f2, self.f3, self.f4, self.f5 = f1, f2, f3, f4, f5
        self.nparams = max(0, (f3 - f2) // 4)
        self.end = None


class Quad:
    __slots__ = ('op', 'raw', 'a', 'b', 'c16', 'c32', 'cf')

    def __init__(self, op, raw):
        self.op, self.raw = op, raw
        self.a, self.b, self.c16 = struct.unpack_from('<HHH', raw, 0)
        self.c32 = struct.unpack_from('<i', raw, 4)[0]
        self.cf = struct.unpack_from('<f', raw, 4)[0]

    @property
    def u32a(self):
        return struct.unpack_from('<I', self.raw, 0)[0]


class ScriptClass:
    def __init__(self):
        self.source = self.name = ''
        self.var_size = 0
        self.vars, self.funcs, self.quads = [], [], []
        self.offset = 0

    @property
    def object_id(self):
        # class names are "<editor object name>_<hex id>", e.g. hidden_pc01_800000c1
        tail = self.name.rsplit('_', 1)
        if len(tail) == 2 and len(tail[1]) == 8:
            try:
                return int(tail[1], 16)
            except ValueError:
                pass
        return None


class Script:
    def __init__(self, path):
        self.path = path
        data = open(path, 'rb').read()
        r = Reader(data)
        if r.raw(8) != b'SBSCRIPT':
            raise ParseError('bad magic')
        self.version = r.f32()
        if self.version != 1.5:
            raise ParseError('unexpected version %r' % self.version)
        n = r.u32()
        self.classes = []
        for _ in range(n):
            c = ScriptClass()
            c.offset = r.p
            c.source = r.str32()
            c.name = r.str32()
            nv = r.u32()
            c.var_size = r.u32()
            for _ in range(nv):
                t = r.u8()
                tn = r.str8()
                vn = r.str32()
                off = r.u32()
                c.vars.append(Var(t, tn, vn, off))
            nf = r.u32()
            for _ in range(nf):
                name = r.str32()
                c.funcs.append(Func(name, *struct.unpack('<6I', r.raw(24))))
            nq = r.u32()
            for _ in range(nq):
                op = r.u8()
                c.quads.append(Quad(op, r.raw(8)))
            fs = sorted(c.funcs, key=lambda f: f.start)
            for i, f in enumerate(fs):
                f.end = fs[i + 1].start if i + 1 < len(fs) else len(c.quads)
            self.classes.append(c)
        self.size = len(data)
        self.consumed = r.p
        if r.p != len(data):
            raise ParseError('%d trailing bytes at 0x%x' % (len(data) - r.p, r.p))
        self.ids = {c.object_id: c.name for c in self.classes if c.object_id is not None}


# ---------------------------------------------------------------------------
def fmt_operand(v, cls, fn=None):
    st = STORAGE[v >> 14]
    off = v & 0x3fff
    if st == 'H':
        for var in cls.vars:
            if var.offset == off:
                return var.name
    return '%s%d' % (st, off)


def fmt_const(c, script):
    if c < 0 and (c & 0xffffffff) >= 0x80000000 and (c & 0xffffffff) <= 0x8fffffff:
        u = c & 0xffffffff
        nm = script.ids.get(u)
        return '0x%08x' % u + (' <%s>' % nm if nm else '')
    return str(c)


def disasm_class(script, cls, out):
    w = out.append
    oid = cls.object_id
    w('class %s%s   ; file+0x%x, %d quads, var block %d bytes'
      % (cls.name, (' (object 0x%08x)' % oid) if oid is not None else '', cls.offset,
         len(cls.quads), cls.var_size))
    for v in cls.vars:
        w('    var %-8s %-24s ; H%d' % (v.typestr(), v.name, v.offset))
    starts = {f.start: f for f in cls.funcs}
    labels = set()
    for q in cls.quads:
        nm = OPS.get(q.op, ('?', ''))[0]
        if nm in ('GOTO',) and q.u32a != 0xffffffff:
            labels.add(q.u32a)
        elif nm in ('IFNZ', 'IFZ'):
            labels.add(q.c32)
    pending = []
    ldc = {}        # operand -> constant text from LDI/LDF in the current LDI/NATIVEPARAM run
    last_ret = '?'
    for i, q in enumerate(cls.quads):
        if i in starts:
            f = starts[i]
            w('')
            w('  func %s   ; quads %d..%d  nparams=%d ret=%d parambytes=%d (f1=%d) locals=%d temps=%d'
              % (f.name, f.start, f.end - 1, f.nparams, f.f2, f.f3, f.f1, f.f4, f.f5))
            h = HANDLERS.get(f.name)
            if h:
                w('  ; engine handler: params %s; returns %s; %s' % h)
        if i in labels and i not in starts:
            w('   L%d:' % i)
        nm, fmt = OPS.get(q.op, ('OP_%02x' % q.op, '?'))
        A = lambda: fmt_operand(q.a, cls)
        B = lambda: fmt_operand(q.b, cls)
        C = lambda: fmt_operand(q.c16, cls)
        if nm == 'BEGINFUNC':
            txt = 'BEGINFUNC  locals=%d temps=%d' % (q.a, q.b)
        elif nm == 'PARAM':
            txt = 'PARAM      %s' % A()
        elif nm == 'CALL':
            t = q.u32a
            tf = starts.get(t)
            txt = 'CALL       %s' % (tf.name if tf else '@%d' % t)
        elif nm == 'RETURN':
            txt = 'RETURN'
        elif nm == 'RETURNV':
            txt = 'RETURN     %s' % A()
        elif nm == 'GETPARAM':
            txt = '%s := P%d' % (A(), q.c32)
        elif nm == 'SETPARAM':
            txt = 'P%d := %s' % (q.c32, A())
        elif nm == 'GETRETURN':
            txt = '%s := GETRETURN' % A()
        elif nm == 'NATIVEPARAM':
            pending.append(fmt_operand(q.a, cls) if not ldc.get(q.a) else ldc[q.a])
            txt = 'NATIVEPARAM %s' % A()
        elif nm == 'NATIVECALL':
            n = q.u32a
            e = _NAT.get(n)
            args = pending
            pending = []
            warn = ''
            if e and e[0] != len(args):
                warn = '   ; !! %d args pushed, thunk pops %d' % (len(args), e[0])
            kinds = native_args(n)
            shown = ['%s:%s' % (kinds[j], a) if j < len(kinds) else a for j, a in enumerate(args)]
            sg = _SIG.get(n)
            last_ret = sg[3] if sg else '?'
            txt = 'NATIVECALL %s(%s)  ; #%d -> %s%s' % (native_name(n), ', '.join(shown), n,
                                                       last_ret, warn)
        elif nm == 'NATIVEGETRETURN':
            txt = '%s := NATIVEGETRETURN   ; %s' % (A(), last_ret)
        elif nm == 'GOTO':
            if q.u32a == 0xffffffff:
                txt = 'GOTO       -1   ; unresolved jump emitted by compiler (break/continue?)'
            else:
                txt = 'GOTO       L%d' % q.u32a
        elif nm == 'IFNZ':
            txt = 'IF %s != 0 GOTO L%d' % (A(), q.c32)
        elif nm == 'IFZ':
            txt = 'IF %s == 0 GOTO L%d' % (A(), q.c32)
        elif nm in ('MOVI', 'MOVF'):
            txt = '%s := %s' % (A(), B()) + ('   ; float' if nm == 'MOVF' else '')
        elif nm == 'LDI':
            txt = '%s := %s' % (A(), fmt_const(q.c32, script))
        elif nm == 'LDF':
            txt = '%s := %rf' % (A(), q.cf)
        elif nm in ('NEGI', 'NEGF'):
            txt = '%s := -%s' % (A(), B()) + ('   ; float' if nm == 'NEGF' else '')
        elif nm == 'FTOI':
            txt = '%s := (int) %s' % (A(), B())
        elif nm == 'ITOF':
            txt = '%s := (float) %s' % (A(), B())
        elif nm in BINOP_SYM:
            txt = '%s := %s %s %s' % (A(), B(), BINOP_SYM[nm], C())
        else:
            txt = '%s %s' % (nm, q.raw.hex())
        if nm == 'LDI':
            ldc[q.a] = '%s=%s' % (fmt_operand(q.a, cls), fmt_const(q.c32, script))
        elif nm == 'LDF':
            ldc[q.a] = '%s=%rf' % (fmt_operand(q.a, cls), q.cf)
        elif nm != 'NATIVEPARAM' or i in labels:
            ldc = {}
        w('    %5d  %02x %s  %s' % (i, q.op, q.raw.hex(), txt))
    w('')


def disasm(script):
    out = ['; %s' % os.path.basename(script.path),
           '; SBSCRIPT v%s, %d classes, %d bytes' % (script.version, len(script.classes), script.size),
           '; operands: G<off>/H<off>/S<off>/T<off> = storage class + byte offset (H vars named),',
           ';           P<off> = caller-pushed parameter block (P0 = first param, return slot after params),',
           ';           natives shown as name(kind:arg, ...) ; #index -> return kind;',
           ';           arg "T4=12" = operand T4 holding constant 12 just loaded by LDI',
           '']
    for c in script.classes:
        disasm_class(script, c, out)
    return '\n'.join(out)


def info(script):
    print('%s: SBSCRIPT v%s, %d bytes, %d classes, source %r'
          % (script.path, script.version, script.size, len(script.classes),
             script.classes[0].source if script.classes else ''))
    for c in script.classes:
        oid = c.object_id
        print('  %-36s %s vars=%d(%dB) funcs=%d quads=%d' % (
            c.name, ('0x%08x' % oid) if oid is not None else '          ',
            len(c.vars), c.var_size, len(c.funcs), len(c.quads)))
        print('      ' + ', '.join(f.name for f in sorted(c.funcs, key=lambda f: f.start)))


def check(script, notes=None):
    """Semantic checks; returns list of problems (oddities go to notes)."""
    probs = []
    if notes is None:
        notes = []
    for c in script.classes:
        starts = {f.start for f in c.funcs}
        n = len(c.quads)
        for f in c.funcs:
            if f.start >= n:
                probs.append('%s.%s start out of range' % (c.name, f.name))
            elif c.quads[f.start].op != 0x03:
                probs.append('%s.%s does not begin with BEGINFUNC' % (c.name, f.name))
            elif (c.quads[f.start].a, c.quads[f.start].b) != (f.f4, f.f5):
                probs.append('%s.%s BEGINFUNC sizes != header f4/f5' % (c.name, f.name))
        pushed = 0
        for i, q in enumerate(c.quads):
            if q.op not in OPS:
                probs.append('%s q%d unknown op 0x%02x' % (c.name, i, q.op))
                continue
            nm = OPS[q.op][0]
            if nm == 'GOTO' and q.u32a == 0xffffffff:
                notes.append('%s q%d GOTO -1 (unresolved)' % (c.name, i))
            elif nm == 'GOTO' and not (0 <= q.u32a < n):
                probs.append('%s q%d GOTO out of range' % (c.name, i))
            if nm in ('IFZ', 'IFNZ') and not (0 <= q.c32 < n):
                probs.append('%s q%d IF target out of range' % (c.name, i))
            if nm == 'CALL' and q.u32a not in starts:
                probs.append('%s q%d CALL target %d not a function start' % (c.name, i, q.u32a))
            if nm == 'NATIVEPARAM':
                pushed += 1
            if nm == 'NATIVECALL':
                if q.u32a not in _NAT:
                    probs.append('%s q%d native %d out of table' % (c.name, i, q.u32a))
                elif _NAT[q.u32a][0] != pushed:
                    probs.append('%s q%d native %d: %d args pushed, thunk pops %d'
                                 % (c.name, i, q.u32a, pushed, _NAT[q.u32a][0]))
                pushed = 0
    return probs


def default_files(args):
    if not args:
        here = os.path.dirname(os.path.abspath(__file__))
        args = [os.path.join(here, '..', 'game', 'DATA', 'Levels')]
    files = []
    for a in args:
        if os.path.isdir(a):
            files += sorted(glob.glob(os.path.join(a, '*.scb')))
        else:
            files.append(a)
    return files


def cmd_verify(args):
    files = default_files(args)
    ok = 0
    tot_q = tot_c = 0
    for f in files:
        try:
            s = Script(f)
        except ParseError as e:
            print('FAIL %s: %s' % (f, e))
            continue
        notes = []
        probs = check(s, notes)
        nq = sum(len(c.quads) for c in s.classes)
        tot_q += nq
        tot_c += len(s.classes)
        status = 'OK  ' if not probs else 'WARN'
        if not probs:
            ok += 1
        print('%s %-24s %6d bytes  %3d classes %6d quads%s' % (
            status, os.path.basename(f), s.size, len(s.classes), nq,
            ('  (%d issues, e.g. %s)' % (len(probs), probs[0])) if probs else '')
            + (('  [note: %s]' % '; '.join(notes)) if notes else ''))
    print('%d/%d files parsed to exact EOF with no semantic issues; %d classes, %d quads'
          % (ok, len(files), tot_c, tot_q))
    return 0 if ok == len(files) else 1


def cmd_stats(args):
    files = default_files(args)
    ops = Counter()
    nat = Counter()
    for f in files:
        s = Script(f)
        for c in s.classes:
            for q in c.quads:
                ops[q.op] += 1
                if q.op == 0x0c:
                    nat[q.u32a] += 1
    print('opcodes used:')
    for op in sorted(ops):
        print('  %02x %-16s %7d' % (op, OPS.get(op, ('?',))[0], ops[op]))
    print('natives used: %d of %d distinct' % (len(nat), len(_NAT)))
    for n, k in nat.most_common():
        print('  #%3d %-36s %6d' % (n, native_name(n), k))


def native_usage(files=None):
    nat = Counter()
    for f in default_files(files or []):
        s = Script(f)
        for c in s.classes:
            for q in c.quads:
                if q.op == 0x0c:
                    nat[q.u32a] += 1
    return nat


def natives_json(files=None):
    import json
    use = native_usage(files)
    src = {'E': 'error-string', 'I': 'inferred'}
    conf = {'O': 'observed', 'I': 'inferred', '?': 'unknown'}
    out = []
    for i in sorted(_NAT):
        na, thunk_ret, th, im = _NAT[i]
        nm, sc, args, ret, cf, desc = _SIG[i]
        out.append({'index': i, 'name': nm, 'name_source': src[sc],
                    'args': native_args(i), 'returns': ret, 'thunk_return': thunk_ret,
                    'purpose_confidence': conf[cf], 'description': desc,
                    'used_by_scripts': use.get(i, 0), 'thunk': '0x%06x' % th, 'impl': '0x%06x' % im})
    return json.dumps({'arg_kinds': ARG_KINDS, 'natives': out}, indent=1) + '\n'


def cmd_natives(rest):
    if '--json' in rest:
        rest = [a for a in rest if a != '--json']
        outp = None
        if '-o' in rest:
            outp = rest[rest.index('-o') + 1]
        text = natives_json()
        if outp:
            with open(outp, 'w') as fh:
                fh.write(text)
        else:
            sys.stdout.write(text)
        return
    print('idx nargs thunk-ret thunk    impl     src conf name(args) -> ret')
    for i in sorted(_NAT):
        na, ret, th, im = _NAT[i]
        nm, sc, args, r2, cf, desc = _SIG[i]
        print('%3d %d     %-5s     0x%06x 0x%06x %s   %s    %s(%s) -> %s' % (
            i, na, ret, th, im, sc, cf, nm, args.replace(',', ', '), r2))


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    cmd, rest = argv[1], argv[2:]
    if cmd == 'info':
        for f in rest:
            info(Script(f))
    elif cmd == 'disasm':
        outp = None
        if '-o' in rest:
            i = rest.index('-o')
            outp = rest[i + 1]
            rest = rest[:i] + rest[i + 2:]
        text = '\n'.join(disasm(Script(f)) for f in rest)
        if outp:
            with open(outp, 'w') as fh:
                fh.write(text + '\n')
        else:
            sys.stdout.write(text + '\n')
    elif cmd == 'verify':
        return cmd_verify(rest)
    elif cmd == 'stats':
        cmd_stats(rest)
    elif cmd == 'natives':
        cmd_natives(rest)
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
