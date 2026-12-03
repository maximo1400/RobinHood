#!/usr/bin/env python3
"""rhscript.py - parser / disassembler for Robin Hood: The Legend of Sherwood
compiled mission scripts (.scb, "SBSCRIPT" v1.5).

Usage:
  python3 -I tools/rhscript.py info   FILE.scb
  python3 -I tools/rhscript.py disasm FILE.scb [-o OUT.txt]
  python3 -I tools/rhscript.py verify [DIR_OR_FILES...]     (default: game/DATA/Levels)
  python3 -I tools/rhscript.py natives [--json [-o F]]       (native table / notes/natives.json)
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
# Native functions: index -> (nargs, ret, name, confidence, thunk, impl)
# nargs/ret/thunk/impl observed from the registration routine at 0x4075c0
# (fills table *0x6c1944 with 265 thunks) and each thunk's arg-popping code.
# ret: 'void' (thunk returns 0), 'bool' (and eax,0xff), 'int' (raw eax / pointer).
# confidence: 'S' = name appears verbatim in an error string inside the impl,
#             'I' = inferred from error text / tiny body, '' = unknown.
_NAT = {
    0: (2, 'void', 0x404a80, 0x577090, '', ''),
    1: (2, 'void', 0x404ab0, 0x5770b0, 'SetScriptGlobal', 'I'),
    2: (1, 'int', 0x404ae0, 0x577100, 'GetScriptGlobal', 'I'),
    3: (1, 'int', 0x404b00, 0x571590, 'GetActor', 'I'),
    4: (1, 'int', 0x404b20, 0x5716a0, 'GetGate', 'I'),
    5: (1, 'int', 0x404b40, 0x571700, 'GetPatch', 'I'),
    6: (1, 'int', 0x404b60, 0x5714f0, 'GetLocation', 'I'),
    7: (1, 'int', 0x404b80, 0x5755f0, 'GetSoundSource', 'I'),
    8: (1, 'int', 0x404ba0, 0x571760, '', ''),
    9: (1, 'int', 0x404bc0, 0x571780, '', ''),
    10: (1, 'int', 0x404be0, 0x579bd0, '', ''),
    11: (1, 'int', 0x404c00, 0x579c90, '', ''),
    12: (1, 'int', 0x404c20, 0x579d00, '', ''),
    13: (1, 'int', 0x404c40, 0x579d70, '', ''),
    14: (1, 'int', 0x404c60, 0x579de0, 'GetSoundSourceIndex', 'S'),
    15: (1, 'int', 0x404c80, 0x579e80, '', ''),
    16: (1, 'int', 0x404ca0, 0x579ef0, '', ''),
    17: (1, 'void', 0x404cc0, 0x5714a0, '', ''),
    18: (1, 'bool', 0x404cf0, 0x571270, 'CameraScrollTo?', 'I'),
    19: (2, 'bool', 0x404d20, 0x571330, 'CameraMoveTo?', 'I'),
    20: (1, 'bool', 0x404d50, 0x5713f0, 'CameraJumpTo?', 'I'),
    21: (1, 'bool', 0x404d80, 0x571200, 'SetZoom', 'I'),
    22: (1, 'bool', 0x404db0, 0x5714b0, '', ''),
    23: (0, 'void', 0x404de0, 0x576170, '', ''),
    24: (2, 'void', 0x404df0, 0x5788a0, 'SetMinimapDisplay', 'I'),
    25: (2, 'void', 0x404e20, 0x578c70, 'ForceEmergencyBox', 'I'),
    26: (2, 'void', 0x404e50, 0x5785b0, '', ''),
    27: (1, 'void', 0x404e80, 0x5785d0, '', ''),
    28: (1, 'void', 0x404eb0, 0x570a30, '', ''),
    29: (0, 'void', 0x404ee0, 0x578c60, '', ''),
    30: (0, 'bool', 0x404ef0, 0x570f00, 'BeginSequence?', 'I'),
    31: (0, 'bool', 0x404f00, 0x571020, 'EndSequence', 'I'),
    32: (0, 'int', 0x404f10, 0x571100, 'IncrementSequenceLevel', 'I'),
    33: (1, 'bool', 0x404f20, 0x572ab0, 'RecordScrollCameraTo', 'S'),
    34: (1, 'bool', 0x404f50, 0x572ba0, 'RecordJumpCameraTo', 'S'),
    35: (1, 'bool', 0x404f80, 0x572d50, 'RecordSetZoom', 'S'),
    36: (1, 'bool', 0x404fb0, 0x572e40, 'RecordDisplayMap', 'S'),
    37: (3, 'bool', 0x404fe0, 0x577d30, 'RecordActionAvailable', 'S'),
    38: (2, 'bool', 0x405020, 0x577e70, 'RecordCharacterAvailable', 'S'),
    39: (1, 'bool', 0x405050, 0x577f30, 'RecordLockCameraOn', 'S'),
    40: (0, 'bool', 0x405080, 0x577fe0, 'RecordClearCameraLock', 'S'),
    41: (1, 'bool', 0x405090, 0x572a20, 'RecordPlayDialog', 'S'),
    42: (2, 'bool', 0x4050c0, 0x572c70, 'RecordMoveCameraTo', 'S'),
    43: (2, 'void', 0x4050f0, 0x578cb0, 'RecordSendMessage', 'S'),
    44: (4, 'void', 0x405120, 0x578e50, 'RecordSendMessageWithArguments', 'S'),
    45: (3, 'bool', 0x405150, 0x5740b0, 'RecordMove', 'S'),
    46: (4, 'bool', 0x405180, 0x577650, 'RecordEnterGame', 'S'),
    47: (4, 'bool', 0x4051c0, 0x5779a0, '', ''),
    48: (2, 'bool', 0x405200, 0x574e70, 'RecordTurnTo', 'S'),
    49: (2, 'bool', 0x405230, 0x573190, 'RecordPlayAnim', 'S'),
    50: (2, 'bool', 0x405260, 0x573280, 'RecordPlayAnimLoop', 'S'),
    51: (2, 'bool', 0x405290, 0x573370, 'RecordPlayAnimFreeze', 'S'),
    52: (1, 'bool', 0x4052c0, 0x575120, 'RecordLockAI', 'S'),
    53: (1, 'bool', 0x4052f0, 0x5751d0, 'RecordUnlockAI', 'S'),
    54: (0, 'bool', 0x405320, 0x5753d0, 'RecordLockUser', 'S'),
    55: (0, 'bool', 0x405330, 0x575470, 'RecordUnLockUser', 'S'),
    56: (1, 'bool', 0x405340, 0x575350, 'RecordTimer', 'S'),
    57: (4, 'bool', 0x405370, 0x573d10, 'RecordSeekActor', 'S'),
    58: (1, 'bool', 0x4053b0, 0x6390a0, '(stub: returns 0)', 'I'),
    59: (3, 'bool', 0x4053e0, 0x573450, 'RecordAction', 'S'),
    60: (3, 'bool', 0x405410, 0x574f80, 'RecordReplaceAnim', 'S'),
    61: (2, 'bool', 0x405440, 0x575050, 'RecordRestoreAnim', 'S'),
    62: (3, 'bool', 0x405470, 0x5730b0, 'RecordSpeakPC', 'S'),
    63: (3, 'bool', 0x4054a0, 0x574a70, 'RecordTakeCorpse', 'S'),
    64: (3, 'bool', 0x4054d0, 0x574860, 'RecordEnterBuilding?', 'I'),
    65: (1, 'bool', 0x405500, 0x574db0, 'RecordLeaveCorpse', 'S'),
    66: (1, 'bool', 0x405530, 0x570dd0, '', ''),
    67: (1, 'void', 0x405560, 0x5783b0, 'RecordStartMobileElement', 'S'),
    68: (1, 'void', 0x405590, 0x578430, 'RecordStopMobileElement', 'S'),
    69: (2, 'bool', 0x4055c0, 0x572ef0, 'RecordSpeak', 'S'),
    70: (6, 'bool', 0x4055f0, 0x573da0, 'RecordSeekActorMessage', 'S'),
    71: (8, 'bool', 0x405630, 0x573f00, 'RecordSeekActorMessageWithArguments', 'S'),
    72: (1, 'void', 0x405680, 0x5784b0, 'RecordActiveMobileElement', 'S'),
    73: (1, 'void', 0x4056b0, 0x578530, 'RecordDeactivateMobileElement', 'S'),
    74: (0, 'int', 0x4056e0, 0x578050, '', ''),
    75: (0, 'int', 0x4056f0, 0x5714d0, 'GetNumberOfActors?', 'I'),
    76: (1, 'bool', 0x405700, 0x570a70, 'IsActor?', 'I'),
    77: (1, 'bool', 0x405730, 0x570ae0, 'IsActorObject', 'S'),
    78: (1, 'bool', 0x405760, 0x570a90, 'IsActorCharacter', 'S'),
    79: (1, 'bool', 0x405790, 0x570b80, 'IsActorPC', 'S'),
    80: (1, 'bool', 0x4057c0, 0x570c10, 'IsActorNPC', 'S'),
    81: (1, 'bool', 0x4057f0, 0x570c60, 'IsActorSoldier', 'S'),
    82: (1, 'bool', 0x405820, 0x570cb0, 'IsActorCivilian', 'S'),
    83: (1, 'bool', 0x405850, 0x570bd0, 'IsActorAnimal', 'S'),
    84: (1, 'bool', 0x405880, 0x570b30, 'IsActorCart', 'S'),
    85: (1, 'bool', 0x4058b0, 0x570a50, 'IsNull', 'I'),
    86: (2, 'bool', 0x4058e0, 0x570a60, 'IsSame', 'I'),
    87: (1, 'bool', 0x405910, 0x579a70, 'IsActorDead', 'S'),
    88: (1, 'bool', 0x405940, 0x579ac0, 'IsActorKO', 'S'),
    89: (1, 'bool', 0x405970, 0x579b10, 'IsActorTied', 'S'),
    90: (1, 'bool', 0x4059a0, 0x579b60, 'IsActorHS', 'S'),
    91: (1, 'int', 0x4059d0, 0x5762d0, 'GetPosture', 'I'),
    92: (2, 'void', 0x4059f0, 0x5763e0, 'SetPosture', 'I'),
    93: (1, 'int', 0x405a20, 0x571a70, 'GetActorDirection', 'I'),
    94: (2, 'bool', 0x405a40, 0x571ab0, 'SetActorDirection', 'I'),
    95: (1, 'int', 0x405a70, 0x5717a0, 'GetActorLocation', 'S'),
    96: (2, 'bool', 0x405a90, 0x5718d0, 'SetActorLocation', 'I'),
    97: (2, 'bool', 0x405ac0, 0x571de0, 'IsCharacterInside', 'I'),
    98: (2, 'bool', 0x405af0, 0x577cf0, '', ''),
    99: (1, 'bool', 0x405b20, 0x570e70, 'UnBlip', 'S'),
    100: (1, 'int', 0x405b50, 0x571550, 'GetMovementStyle', 'S'),
    101: (1, 'int', 0x405b70, 0x578060, 'GetAction', 'S'),
    102: (3, 'void', 0x405b90, 0x577500, 'InflictPain', 'I'),
    103: (1, 'bool', 0x405bc0, 0x571b30, 'StopActor', 'I'),
    104: (2, 'bool', 0x405bf0, 0x578160, 'NPCSees', 'I'),
    105: (1, 'void', 0x405c20, 0x5786b0, 'EnableViewCone', 'I'),
    106: (0, 'bool', 0x405c50, 0x578820, '', ''),
    107: (1, 'void', 0x405c60, 0x578830, '', ''),
    108: (3, 'bool', 0x405c90, 0x578690, '', ''),
    109: (2, 'void', 0x405cc0, 0x578d80, 'SendMessage', 'I'),
    110: (4, 'void', 0x405cf0, 0x578f20, 'SendMessageWithArguments', 'I'),
    111: (0, 'int', 0x405d20, 0x579a20, '(stub: returns 0)', 'I'),
    112: (1, 'bool', 0x405d30, 0x578710, '', ''),
    113: (1, 'bool', 0x405d60, 0x575640, 'Deactivate', 'I'),
    114: (1, 'bool', 0x405d90, 0x5756f0, 'Activate', 'S'),
    115: (3, 'bool', 0x405dc0, 0x575760, 'SetActionAvailable', 'I'),
    116: (2, 'bool', 0x405e00, 0x575870, 'SetCharacterAvailable', 'I'),
    117: (3, 'bool', 0x405e30, 0x572300, 'SetProperty', 'I'),
    118: (2, 'int', 0x405e60, 0x571fb0, 'GetProperty', 'I'),
    119: (0, 'bool', 0x405e90, 0x5761f0, '', ''),
    120: (0, 'bool', 0x405ea0, 0x576260, '', ''),
    121: (0, 'int', 0x405eb0, 0x576a30, '', ''),
    122: (0, 'int', 0x405ec0, 0x576af0, '', ''),
    123: (2, 'bool', 0x405ed0, 0x575af0, 'SetAlertState', 'I'),
    124: (1, 'int', 0x405f00, 0x575bf0, 'GetAlertState', 'I'),
    125: (2, 'bool', 0x405f20, 0x575c80, 'SetAIState', 'I'),
    126: (1, 'int', 0x405f50, 0x575e20, 'GetAIState', 'I'),
    127: (2, 'bool', 0x405f70, 0x575ee0, '', ''),
    128: (1, 'int', 0x405fa0, 0x575f00, 'GetAttitude', 'I'),
    129: (3, 'bool', 0x405fc0, 0x575f70, 'SetAILevel', 'I'),
    130: (3, 'void', 0x405ff0, 0x575fc0, 'StareAtActor', 'I'),
    131: (3, 'void', 0x406020, 0x5760b0, 'StareAtLocation', 'I'),
    132: (2, 'void', 0x406050, 0x576c50, 'SetPatrolPath', 'I'),
    133: (3, 'void', 0x406080, 0x576cc0, 'SetPost', 'I'),
    134: (2, 'void', 0x4060b0, 0x576d80, 'LockAI', 'I'),
    135: (1, 'void', 0x4060e0, 0x576e00, 'UnlockAI', 'I'),
    136: (2, 'void', 0x406110, 0x576eb0, 'ForceBattleDecision', 'I'),
    137: (2, 'void', 0x406140, 0x571160, 'MakeNoise', 'S'),
    138: (2, 'void', 0x406170, 0x576bb0, 'Freeze', 'I'),
    139: (1, 'void', 0x4061a0, 0x576c30, '', ''),
    140: (2, 'void', 0x4061d0, 0x5780d0, 'SetPathWalkingStyle', 'I'),
    141: (1, 'int', 0x406200, 0x579a30, 'GetRank', 'I'),
    142: (1, 'bool', 0x406220, 0x570d00, 'IsAnimationActive', 'S'),
    143: (2, 'bool', 0x406250, 0x570d80, 'SetAnimationState', 'S'),
    144: (1, 'bool', 0x406280, 0x570e20, '', ''),
    145: (1, 'bool', 0x4062b0, 0x570e30, '', ''),
    146: (1, 'bool', 0x4062e0, 0x570e50, '', ''),
    147: (0, 'bool', 0x406310, 0x575510, '', ''),
    148: (0, 'bool', 0x406320, 0x575530, '', ''),
    149: (1, 'bool', 0x406330, 0x575560, '', ''),
    150: (1, 'bool', 0x406360, 0x575590, '', ''),
    151: (1, 'bool', 0x406390, 0x5755c0, '', ''),
    152: (1, 'bool', 0x4063c0, 0x577150, 'RemoveActorFromBuilding', 'I'),
    153: (2, 'bool', 0x4063f0, 0x577220, 'RemoveActorFromScriptZone', 'I'),
    154: (2, 'bool', 0x406420, 0x577390, 'AddActorToScriptZone', 'I'),
    155: (1, 'void', 0x406450, 0x578c50, '(stub: no-op)', 'I'),
    156: (2, 'void', 0x406480, 0x5781f0, 'PutActorInBuilding', 'I'),
    157: (2, 'void', 0x4064b0, 0x5782a0, '', ''),
    158: (1, 'int', 0x4064e0, 0x571ea0, 'IsAnyCharacterInside', 'I'),
    159: (0, 'int', 0x405d20, 0x579a20, '(stub: returns 0)', 'I'),
    160: (2, 'int', 0x406500, 0x571b80, 'GetDistance', 'S'),
    161: (1, 'int', 0x406530, 0x578680, 'Random', 'I'),
    162: (1, 'void', 0x406550, 0x579f10, '', ''),
    163: (0, 'int', 0x406580, 0x5791d0, '', ''),
    164: (1, 'int', 0x406590, 0x5791f0, '', ''),
    165: (1, 'void', 0x4065b0, 0x579210, 'AddPCToNextMissionTeam', 'I'),
    166: (1, 'void', 0x4065e0, 0x579280, 'RemovePCFromNextMissionTeam', 'I'),
    167: (0, 'int', 0x406610, 0x5792d0, '', ''),
    168: (1, 'int', 0x406620, 0x579350, '', ''),
    169: (1, 'bool', 0x406640, 0x5793a0, '', ''),
    170: (0, 'bool', 0x406670, 0x5793e0, '', ''),
    171: (0, 'int', 0x406680, 0x5793f0, '', ''),
    172: (0, 'int', 0x406690, 0x579410, '', ''),
    173: (0, 'bool', 0x4066a0, 0x5795b0, '', ''),
    174: (0, 'int', 0x4066b0, 0x579300, '(HQ-mission method)', 'I'),
    175: (2, 'void', 0x4066c0, 0x579000, '', ''),
    176: (2, 'void', 0x4066f0, 0x5790b0, 'SetCompanyNumber', 'I'),
    177: (2, 'void', 0x406720, 0x5790f0, 'SetAlwaysAttentive', 'S'),
    178: (1, 'void', 0x406750, 0x5795c0, 'WinBlazon', 'S'),
    179: (1, 'void', 0x406780, 0x5796d0, 'LoseBlazon', 'S'),
    180: (2, 'void', 0x4067b0, 0x579760, 'SetInvisible', 'S'),
    181: (1, 'bool', 0x4067e0, 0x5797c0, 'IsInvisible', 'S'),
    182: (1, 'bool', 0x406810, 0x579810, '', ''),
    183: (1, 'bool', 0x406840, 0x579820, '', ''),
    184: (1, 'bool', 0x406870, 0x579830, '', ''),
    185: (1, 'bool', 0x4068a0, 0x579840, '', ''),
    186: (2, 'void', 0x4068d0, 0x579850, '', ''),
    187: (2, 'void', 0x406900, 0x579870, '', ''),
    188: (2, 'void', 0x406930, 0x579880, '', ''),
    189: (2, 'void', 0x406960, 0x5798a0, '', ''),
    190: (3, 'void', 0x406990, 0x5786f0, '', ''),
    191: (2, 'void', 0x4069c0, 0x5787f0, 'ActivateDoor?', 'I'),
    192: (0, 'int', 0x4069f0, 0x5798c0, '', ''),
    193: (1, 'int', 0x406a00, 0x5798f0, 'GetScrollStatus', 'S'),
    194: (2, 'void', 0x406a20, 0x579950, 'SetScrollStatus', 'S'),
    195: (1, 'int', 0x406a50, 0x579430, 'GetCampaignValue', 'I'),
    196: (2, 'void', 0x406a70, 0x579470, 'SetCampaignCustomValue', 'I'),
    197: (2, 'int', 0x406aa0, 0x5794b0, 'GetNPCCustomValue', 'I'),
    198: (3, 'void', 0x406ad0, 0x579520, 'SetNPCCustomValue', 'I'),
    199: (3, 'void', 0x406b00, 0x5799d0, '', ''),
    200: (2, 'void', 0x406b30, 0x579a00, '', ''),
    201: (1, 'int', 0x406b60, 0x571610, 'GetBeamMe', 'I'),
    202: (1, 'void', 0x406b80, 0x579f30, '', ''),
    203: (1, 'void', 0x406bb0, 0x579fa0, 'RecordDisplayPopupText', 'S'),
    204: (1, 'int', 0x406be0, 0x57a060, 'GetNumberOfActorsInSector', 'S'),
    205: (2, 'int', 0x406c00, 0x57a0a0, 'GetActorInSector', 'S'),
    206: (2, 'int', 0x406c30, 0x57a280, 'BitAnd', 'I'),
    207: (2, 'int', 0x406c60, 0x57a290, 'BitOr', 'I'),
    208: (2, 'int', 0x406c90, 0x57a2a0, 'BitXor', 'I'),
    209: (2, 'bool', 0x406cc0, 0x57a2b0, 'HasPCAction', 'S'),
    210: (1, 'bool', 0x406cf0, 0x57a4c0, 'HasAnyPCAction', 'S'),
    211: (0, 'int', 0x406d20, 0x57a8e0, '', ''),
    212: (4, 'bool', 0x406d30, 0x5743a0, 'RecordMoveNear?', 'I'),
    213: (3, 'int', 0x406d70, 0x571c60, 'ComputeLocationBetween', 'S'),
    214: (1, 'void', 0x406da0, 0x579160, 'DeclareAsCombatTrainer', 'S'),
    215: (1, 'int', 0x406dd0, 0x57a950, '', ''),
    216: (0, 'int', 0x406df0, 0x57aa20, '', ''),
    217: (1, 'int', 0x406e00, 0x57aa50, '', ''),
    218: (2, 'void', 0x406e20, 0x57aa70, 'AddAsSubordinate', 'S'),
    219: (1, 'void', 0x406e50, 0x57acc0, 'RemoveAllSubordinates', 'S'),
    220: (1, 'void', 0x406e80, 0x57ad30, 'SwitchToAlertPath', 'S'),
    221: (1, 'bool', 0x406eb0, 0x57ad90, 'IsActorRider', 'S'),
    222: (1, 'bool', 0x406ee0, 0x570ec0, 'IsUnblipped', 'S'),
    223: (1, 'bool', 0x406f10, 0x579730, 'IsBlazonWon?', 'I'),
    224: (4, 'int', 0x406f40, 0x57adf0, 'CreateRepulsivePoint', 'I'),
    225: (1, 'void', 0x406f70, 0x57ae60, '', ''),
    226: (1, 'void', 0x406fa0, 0x577df0, 'RecordFreezeAll', 'S'),
    227: (1, 'void', 0x406fd0, 0x57ae40, '', ''),
    228: (3, 'void', 0x407000, 0x57aed0, 'SetEmoticon', 'I'),
    229: (1, 'void', 0x407030, 0x5729a0, 'ConfiscateMoney', 'I'),
    230: (1, 'bool', 0x407060, 0x571e30, '', ''),
    231: (1, 'bool', 0x407090, 0x571ef0, 'AreAllEnemiesInsideHS', 'S'),
    232: (1, 'void', 0x4070c0, 0x57afe0, 'AddPCToGang?', 'I'),
    233: (2, 'void', 0x4070f0, 0x5785f0, 'AttachScrollToNPC', 'I'),
    234: (0, 'bool', 0x407120, 0x579690, '', ''),
    235: (1, 'bool', 0x407130, 0x57b080, 'IsBonusItemPickedUp', 'S'),
    236: (0, 'int', 0x407160, 0x57b0f0, 'GetRansomMoney', 'S'),
    237: (1, 'void', 0x407170, 0x57b120, 'SetRansomMoney', 'S'),
    238: (0, 'int', 0x4071a0, 0x57b150, '', ''),
    239: (0, 'void', 0x4071b0, 0x57b160, 'Debrief', 'I'),
    240: (1, 'bool', 0x4071c0, 0x570d40, 'IsActorActive', 'S'),
    241: (3, 'void', 0x4071f0, 0x57b2b0, '', ''),
    242: (3, 'void', 0x407220, 0x57b2f0, 'SetExperiences', 'S'),
    243: (1, 'bool', 0x407250, 0x575290, 'RecordUnBlip', 'S'),
    244: (2, 'void', 0x407280, 0x57b350, '', ''),
    245: (0, 'int', 0x4072b0, 0x57b370, '', ''),
    246: (1, 'bool', 0x4072c0, 0x57b3d0, '', ''),
    247: (1, 'void', 0x4072f0, 0x57b450, 'TransformHandleTargetToTakeTarget', 'S'),
    248: (1, 'bool', 0x407320, 0x57b4f0, 'IsPCSelected', 'S'),
    249: (0, 'int', 0x407350, 0x57b5e0, '', ''),
    250: (1, 'int', 0x407360, 0x57b5f0, 'GetSelectedPC', 'S'),
    251: (0, 'void', 0x407380, 0x57b780, '', ''),
    252: (1, 'void', 0x407390, 0x57b7a0, 'MakePCCrouched', 'S'),
    253: (1, 'bool', 0x4073c0, 0x57b800, '', ''),
    254: (2, 'void', 0x4073f0, 0x57ba50, '', ''),
    255: (1, 'bool', 0x407420, 0x57a6d0, '', ''),
    256: (1, 'int', 0x407450, 0x57ba60, 'GetPCType', 'I'),
    257: (2, 'void', 0x407470, 0x57bdb0, 'SelectPC', 'I'),
    258: (1, 'bool', 0x4074a0, 0x57bed0, 'HasAnyActionSelected', 'S'),
    259: (1, 'int', 0x4074d0, 0x5766f0, 'GetActionState', 'I'),
    260: (2, 'void', 0x4074f0, 0x576830, 'SetActionState', 'I'),
    261: (0, 'bool', 0x407520, 0x57bfe0, '', ''),
    262: (1, 'void', 0x407530, 0x57bff0, '', ''),
    263: (2, 'void', 0x407560, 0x57c500, 'LinkTargetToPatch', 'S'),
    264: (3, 'void', 0x407590, 0x573010, 'ForbidNPCRemark', 'I'),
}


# ---------------------------------------------------------------------------
# Native signatures (workstream F round 2): index -> (name, src, args, ret, conf, description)
#  src : 'E' = name verbatim from an error string in the implementation (or its thunk text),
#        'I' = descriptive name inferred from the implementation body / script usage.
#  args: comma-separated argument kinds (see ARG_KINDS); '' = no args.
#  ret : return kind ('void' = thunk returns 0).
#  conf: 'O' purpose observed in code, 'I' inferred, '?' purpose unknown.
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
_SIG = {
    0: ('InitScriptGlobal', 'I', 'int,int', 'void', 'O', 'Grow the engine script-global vector (engine+0x4c5c) to hold id and store value'),
    1: ('SetScriptGlobal', 'I', 'int,int', 'void', 'O', 'Store value in script global [id]'),
    2: ('GetScriptGlobal', 'I', 'int', 'int', 'O', 'Read script global [id]'),
    3: ('GetActor', 'I', 'int', 'actor', 'O', 'Actor handle by level index (0x6c0f34 list, then engine+0x497c)'),
    4: ('GetGate', 'I', 'int', 'gate', 'O', 'Gate/door handle by level index'),
    5: ('GetPatch', 'I', 'int', 'patch', 'O', 'Patch handle by level index'),
    6: ('GetLocation', 'I', 'int', 'location', 'O', 'Location (point/zone) handle by level index'),
    7: ('GetSoundSource', 'I', 'int', 'sound', 'O', 'Sound-source handle by level index'),
    8: ('GetBuilding', 'I', 'int', 'building', 'I', 'Building handle by index (level+0x40c4)'),
    9: ('GetPath', 'I', 'int', 'path', 'I', 'Patrol path handle by index (0x6c0b9c+8)'),
    10: ('GetActorIndex', 'I', 'actor', 'int', 'O', 'Reverse lookup: level index of actor, -1 if none'),
    11: ('GetGateIndex', 'I', 'gate', 'int', 'O', 'Reverse lookup of a gate, -1 if none'),
    12: ('GetPatchIndex', 'I', 'patch', 'int', 'O', 'Reverse lookup of a patch, -1 if none'),
    13: ('GetLocationIndex', 'I', 'location', 'int', 'O', 'Reverse lookup of a location (level+0x40e4), -1 if none'),
    14: ('GetSoundSourceIndex', 'E', 'sound', 'int', 'O', 'Reverse lookup of a sound source, -1 if none'),
    15: ('GetBuildingIndex', 'I', 'building', 'int', 'O', 'Reverse lookup of a building, -1 if none'),
    16: ('GetPathIndex', 'I', 'path', 'int', 'O', 'Reverse lookup of a path, -1 if none'),
    17: ('ShowDialogBox', 'I', 'int', 'void', '?', 'Opens a UI dialog via FUN_0052b070; exact meaning unknown'),
    18: ('CameraScrollTo', 'I', 'location', 'bool', 'O', 'Scroll camera to location (speed 2.0); error on NULL'),
    19: ('CameraMoveTo', 'I', 'location,float', 'bool', 'O', 'Move camera to location at given speed'),
    20: ('CameraJumpTo', 'I', 'location', 'bool', 'O', 'Jump camera to location ("Trying to move the camera to NULL")'),
    21: ('SetZoom', 'I', 'float', 'bool', 'O', 'Set map zoom (0.5 / 1.0 / 2.0)'),
    22: ('SetScreenFade', 'I', 'bool', 'bool', '?', 'Toggles a display effect FUN_0054b150(p,0) (same as sequence order 9); fade guess'),
    23: ('PostUIEvent24', 'I', '', 'void', '?', 'Posts UI event 0x24; purpose unknown'),
    24: ('SetMinimapDisplay', 'I', 'actor,int', 'void', 'O', 'Minimap dot code for actor (0,1,100-102,111,200-202,222,300-302,333,500,666)'),
    25: ('ForceEmergencyBox', 'I', 'zone,int', 'void', 'I', 'Force emergency box on a zone; int converted to float'),
    26: ('AddObjective', 'I', 'text,bool', 'void', 'I', 'Add mission objective (text id, primary flag) to engine+0x42f4'),
    27: ('CompleteObjective', 'I', 'text', 'void', 'I', 'Mark objective done (FUN_005a2df0)'),
    28: ('SetMissionEndState', 'I', 'int', 'void', 'I', 'Mission result 0 running / 1 / 2 (0x6c0fa8+0x4a58); used by CheckVictoryCondition'),
    29: ('SetMissionEndFlag', 'I', '', 'void', '?', 'Sets 0x6c0fa8+0x4a56 = 1; purpose unknown'),
    30: ('BeginSequence', 'I', '', 'bool', 'O', 'Open a recorded sequence (error text says "Script error in Start")'),
    31: ('EndSequence', 'I', '', 'bool', 'O', 'Close and launch the current sequence (error text "Script Error in Thanx")'),
    32: ('IncrementSequenceLevel', 'I', '', 'int', 'O', 'Increment sequence nesting level, returns it'),
    33: ('RecordScrollCameraTo', 'E', 'location', 'bool', 'O', 'Sequence: scroll camera to location'),
    34: ('RecordJumpCameraTo', 'E', 'location', 'bool', 'O', 'Sequence: jump camera to location'),
    35: ('RecordSetZoom', 'E', 'float', 'bool', 'O', 'Sequence: set zoom'),
    36: ('RecordDisplayMap', 'E', 'int', 'bool', 'O', 'Sequence: show/hide map'),
    37: ('RecordActionAvailable', 'E', 'pc,action,bool', 'bool', 'O', 'Sequence: enable/disable a PC action'),
    38: ('RecordCharacterAvailable', 'E', 'pc,bool', 'bool', 'O', 'Sequence: enable/disable a PC'),
    39: ('RecordLockCameraOn', 'E', 'actor', 'bool', 'O', 'Sequence: lock camera on actor'),
    40: ('RecordClearCameraLock', 'E', '', 'bool', 'O', 'Sequence: clear camera lock'),
    41: ('RecordPlayDialog', 'E', 'text', 'bool', 'O', 'Sequence: play dialog id'),
    42: ('RecordMoveCameraTo', 'E', 'location,int', 'bool', 'O', 'Sequence: move camera to location at speed'),
    43: ('RecordSendMessage', 'E', 'actor,msg', 'void', 'O', 'Sequence: send message (actor NULL = StartUp)'),
    44: ('RecordSendMessageWithArguments', 'E', 'actor,msg,int,int', 'void', 'O', 'Sequence: send message with two args'),
    45: ('RecordMove', 'E', 'actor,location,style', 'bool', 'O', 'Sequence: move actor to location (0 walk, 1 run, 2 ?)'),
    46: ('RecordEnterGame', 'E', 'actor,location,dir,style', 'bool', 'O', 'Sequence: actor enters map at location'),
    47: ('RecordMoveAndFace', 'I', 'actor,location,dir,style', 'bool', 'I', 'Sequence: move to location then face direction (no name string)'),
    48: ('RecordTurnTo', 'E', 'actor,location', 'bool', 'O', 'Sequence: turn actor towards location'),
    49: ('RecordPlayAnim', 'E', 'actor,anim_id', 'bool', 'O', 'Sequence: play animation once'),
    50: ('RecordPlayAnimLoop', 'E', 'actor,anim_id', 'bool', 'O', 'Sequence: loop animation'),
    51: ('RecordPlayAnimFreeze', 'E', 'actor,anim_id', 'bool', 'O', 'Sequence: play animation and hold last frame'),
    52: ('RecordLockAI', 'E', 'actor', 'bool', 'O', 'Sequence: lock AI of actor'),
    53: ('RecordUnlockAI', 'E', 'actor', 'bool', 'O', 'Sequence: unlock AI of actor'),
    54: ('RecordLockUser', 'E', '', 'bool', 'O', 'Sequence: lock player input'),
    55: ('RecordUnLockUser', 'E', '', 'bool', 'O', 'Sequence: unlock player input'),
    56: ('RecordTimer', 'E', 'int', 'bool', 'O', 'Sequence: wait N ticks'),
    57: ('RecordSeekActor', 'E', 'actor,actor,style,float', 'bool', 'O', 'Sequence: actor walks/runs to within distance of target'),
    58: ('Stub58', 'I', 'any', 'bool', 'O', 'Stub: returns 0'),
    59: ('RecordAction', 'E', 'actor,action,int', 'bool', 'O', 'Sequence: actor performs action (arg e.g. antagonist index)'),
    60: ('RecordReplaceAnim', 'E', 'actor,anim_id,anim_id', 'bool', 'O', 'Sequence: replace one animation by another'),
    61: ('RecordRestoreAnim', 'E', 'actor,anim_id', 'bool', 'O', 'Sequence: restore replaced animation'),
    62: ('RecordSpeakPC', 'E', 'pc,text,int', 'bool', 'O', 'Sequence: PC speech'),
    63: ('RecordTakeCorpse', 'E', 'pc,actor,bool', 'bool', 'O', 'Sequence: PC picks up body (run flag)'),
    64: ('RecordEnterBuilding', 'I', 'actor,location,style', 'bool', 'I', 'Sequence: enter building via door within 300 px of location'),
    65: ('RecordLeaveCorpse', 'E', 'pc', 'bool', 'O', 'Sequence: PC drops carried body'),
    66: ('RecordRestartAnimation', 'I', 'anim', 'bool', 'I', 'Sequence: restart/stop background animation (FUN_005bd5b0(0); SetAnimationState error text)'),
    67: ('RecordStartMobileElement', 'E', 'int', 'void', 'O', 'Sequence: start mobile element'),
    68: ('RecordStopMobileElement', 'E', 'int', 'void', 'O', 'Sequence: stop mobile element'),
    69: ('RecordSpeak', 'E', 'human,text', 'bool', 'O', 'Sequence: NPC/PC speech id (<120)'),
    70: ('RecordSeekActorMessage', 'E', 'actor,actor,style,float,actor,msg', 'bool', 'O', 'Sequence: seek target then send message to msgTarget'),
    71: ('RecordSeekActorMessageWithArguments', 'E', 'actor,actor,style,float,actor,msg,int,int', 'bool', 'O', 'Same, message >= 1000 with two args'),
    72: ('RecordActiveMobileElement', 'E', 'int', 'void', 'O', 'Sequence: activate mobile element'),
    73: ('RecordDeactivateMobileElement', 'E', 'int', 'void', 'O', 'Sequence: deactivate mobile element'),
    74: ('GetContextActor', 'I', '', 'actor', 'O', 'Returns *0x6c100c: actor the current handler is about (zone enterer, activated object, ...)'),
    75: ('GetNumberOfActors', 'I', '', 'int', 'O', 'Number of level actors'),
    76: ('IsActorAnimation', 'I', 'actor', 'bool', 'O', 'actor type&3 == 1 (background animation)'),
    77: ('IsActorObject', 'E', 'actor', 'bool', 'O', 'type&3 == 3'),
    78: ('IsActorCharacter', 'E', 'actor', 'bool', 'O', 'type&3 == 0'),
    79: ('IsActorPC', 'E', 'actor', 'bool', 'O', 'type&0xf == 0xc'),
    80: ('IsActorNPC', 'E', 'actor', 'bool', 'O', 'type&0xf == 4'),
    81: ('IsActorSoldier', 'E', 'actor', 'bool', 'O', 'type&0x1f == 0x14'),
    82: ('IsActorCivilian', 'E', 'actor', 'bool', 'O', 'type&0x1f == 4'),
    83: ('IsActorAnimal', 'E', 'actor', 'bool', 'O', 'character with type&7 == 0'),
    84: ('IsActorCart', 'E', 'actor', 'bool', 'O', 'type&3 == 2'),
    85: ('IsNull', 'I', 'any', 'bool', 'O', 'handle == 0'),
    86: ('IsSame', 'I', 'any,any', 'bool', 'O', 'handle == handle'),
    87: ('IsActorDead', 'E', 'actor', 'bool', 'O', 'vfunc +0x48'),
    88: ('IsActorKO', 'E', 'actor', 'bool', 'O', 'knocked out'),
    89: ('IsActorTied', 'E', 'actor', 'bool', 'O', 'state 0x12'),
    90: ('IsActorHS', 'E', 'actor', 'bool', 'O', 'dead, tied or KO ("hors service")'),
    91: ('GetPosture', 'I', 'human', 'posture', 'O', 'Posture code (0,2,4..16,666)'),
    92: ('SetPosture', 'I', 'human,posture', 'void', 'I', 'Set posture'),
    93: ('GetActorDirection', 'I', 'actor', 'dir', 'O', 'Facing 0..15'),
    94: ('SetActorDirection', 'I', 'actor,dir', 'bool', 'O', 'Set facing'),
    95: ('GetActorLocation', 'E', 'actor', 'location', 'O', 'Allocates a temporary location at the actor position'),
    96: ('SetActorLocation', 'I', 'actor,location', 'bool', 'O', 'Teleport actor (NULL location = remove from map)'),
    97: ('IsCharacterInside', 'I', 'actor,zone', 'bool', 'O', 'Actor is inside zone'),
    98: ('IsActorInBuilding', 'I', 'actor,building', 'bool', 'I', 'Actor inside building (0 = any interior)'),
    99: ('UnBlip', 'E', 'actor', 'bool', 'O', 'Clear blipped flag (actor+8)'),
    100: ('GetMovementStyle', 'E', 'actor', 'bool', 'O', 'Returns (style == 3)'),
    101: ('GetAction', 'E', 'actor', 'action', 'O', 'Current action of actor'),
    102: ('InflictPain', 'I', 'actor,int,bool', 'void', 'I', 'Damage actor by amount'),
    103: ('StopActor', 'I', 'actor', 'bool', 'O', 'Stop current movement/orders'),
    104: ('NPCSees', 'I', 'npc,human', 'bool', 'O', 'NPC can see character'),
    105: ('EnableViewCone', 'I', 'npc', 'void', 'O', 'Enable view cone display'),
    106: ('GetUIFlag17', 'I', '', 'bool', '?', 'Reads a UI flag (+0x17); unknown'),
    107: ('SetUIFlag17', 'I', 'bool', 'void', '?', 'Sets that UI flag and posts UI event 0x27; unknown'),
    108: ('CallFilterAIEvent', 'I', 'any,int,int', 'bool', 'I', 'Invokes script handler FilterAIEvent(arg2,arg3)'),
    109: ('SendMessage', 'I', 'actor,msg', 'void', 'O', 'Call ProcessMessage(msg,0,0) on actor script (NULL = StartUp)'),
    110: ('SendMessageWithArguments', 'I', 'actor,msg,int,int', 'void', 'O', 'ProcessMessage(msg,a1,a2)'),
    111: ('GetNullActor', 'I', '', 'actor', 'O', 'Returns 0 (shared thunk with #159)'),
    112: ('Select', 'E', 'int', 'bool', 'O', 'Select PCs by mask (31 all, 0 none) ("For the method Select")'),
    113: ('Deactivate', 'I', 'actor', 'bool', 'O', 'Deactivate actor (actor+0x12)'),
    114: ('Activate', 'E', 'actor', 'bool', 'O', 'Activate actor'),
    115: ('SetActionAvailable', 'I', 'pc,action,bool', 'bool', 'O', 'Enable/disable PC action 0..5'),
    116: ('SetCharacterAvailable', 'I', 'pc,bool', 'bool', 'O', 'Enable/disable PC'),
    117: ('SetProperty', 'I', 'actor,int,int', 'bool', 'O', 'Property 0 arrows, 1 money, 2 life, 3 concussion, ...'),
    118: ('GetProperty', 'I', 'actor,int', 'int', 'O', 'Read property'),
    119: ('IsAnyCivilianDead', 'I', '', 'bool', 'O', ''),
    120: ('IsAnySoldierDead', 'I', '', 'bool', 'O', ''),
    121: ('GetMaxSoldierAlertState', 'I', '', 'int', 'O', '0..2'),
    122: ('GetMaxCivilianAlertState', 'I', '', 'int', 'I', '0..2'),
    123: ('SetAlertState', 'I', 'npc,int', 'bool', 'O', '0 calm, 1 suspicious, 2 alert'),
    124: ('GetAlertState', 'I', 'npc', 'int', 'O', ''),
    125: ('SetAIState', 'I', 'npc,int', 'bool', 'O', 'AI state (1,3,7,...)'),
    126: ('GetAIState', 'I', 'npc', 'int', 'O', ''),
    127: ('SetAIAttitude', 'E', 'npc,int', 'bool', 'O', 'Obsolete: only raises an error'),
    128: ('GetAttitude', 'I', 'npc', 'int', 'O', ''),
    129: ('SetAILevel', 'I', 'npc,int,int', 'bool', 'O', 'No-op'),
    130: ('StareAtActor', 'I', 'npc,actor,int', 'void', 'O', 'NPC stares at actor for duration'),
    131: ('StareAtLocation', 'I', 'npc,location,int', 'void', 'O', 'NPC stares at location'),
    132: ('SetPatrolPath', 'I', 'npc,path', 'void', 'O', ''),
    133: ('SetPost', 'I', 'npc,location,dir', 'void', 'O', 'Guard post and facing'),
    134: ('LockAI', 'I', 'actor,bool', 'void', 'O', ''),
    135: ('UnlockAI', 'I', 'actor', 'void', 'O', ''),
    136: ('ForceBattleDecision', 'I', 'soldier,int', 'void', 'I', ''),
    137: ('MakeNoise', 'E', 'location,int', 'void', 'O', 'Noise at location (0/1 loudness)'),
    138: ('Freeze', 'I', 'human,bool', 'void', 'O', ''),
    139: ('SetEngineFlag4d84', 'I', 'bool', 'void', '?', 'Sets engine+0x4d84; unknown'),
    140: ('SetPathWalkingStyle', 'I', 'npc,style', 'void', 'O', '0 walk / 1 run'),
    141: ('GetRank', 'I', 'soldier', 'int', 'O', ''),
    142: ('IsAnimationActive', 'E', 'anim', 'bool', 'O', ''),
    143: ('SetAnimationState', 'E', 'anim,bool', 'bool', 'O', ''),
    144: ('IsPatchActive', 'I', 'patch', 'bool', 'O', 'First byte of patch'),
    145: ('ActivatePatch', 'I', 'patch', 'bool', 'O', 'FUN_00550150, plays sound 0x95'),
    146: ('DeactivatePatch', 'I', 'patch', 'bool', 'O', 'Plays sound 0x94'),
    147: ('StopAllScriptSounds', 'I', '', 'bool', 'I', ''),
    148: ('RestartAmbientSounds', 'I', '', 'bool', 'I', ''),
    149: ('PlaySoundSource', 'I', 'sound', 'bool', 'I', ''),
    150: ('StopSoundSource', 'I', 'sound', 'bool', 'I', ''),
    151: ('DestroySoundSource', 'I', 'sound', 'bool', 'I', ''),
    152: ('RemoveActorFromBuilding', 'I', 'actor', 'bool', 'O', ''),
    153: ('RemoveActorFromScriptZone', 'I', 'actor,zone', 'bool', 'O', ''),
    154: ('AddActorToScriptZone', 'I', 'actor,zone', 'bool', 'O', ''),
    155: ('Stub155', 'I', 'any', 'void', 'O', 'No-op'),
    156: ('PutActorInBuilding', 'I', 'actor,building', 'void', 'O', ''),
    157: ('SetZoneFlag', 'I', 'zone,bool', 'void', '?', 'Sets a flag on zone and its actors; unknown'),
    158: ('GetFirstActorInSector', 'I', 'zone', 'actor', 'O', 'First actor inside zone (0 if empty)'),
    159: ('GetNullLocation', 'I', '', 'location', 'O', 'Returns 0 (shared thunk with #111)'),
    160: ('GetDistance', 'E', 'location,location', 'int', 'O', ''),
    161: ('Random', 'I', 'int', 'int', 'O', '0..n-1'),
    162: ('DebugPrint', 'I', 'int', 'void', 'I', 'printf("%d\\n")'),
    163: ('GetNumberOfGangMembers', 'I', '', 'int', 'O', ''),
    164: ('GetGangMemberPC', 'I', 'int', 'pc', 'O', 'FUN_004e3020'),
    165: ('AddPCToNextMissionTeam', 'I', 'pc', 'void', 'O', ''),
    166: ('RemovePCFromNextMissionTeam', 'I', 'pc', 'void', 'O', ''),
    167: ('GetNumberOfMissionTeamProfiles', 'I', '', 'int', 'O', ''),
    168: ('GetMissionTeamPC', 'I', 'int', 'pc', 'O', ''),
    169: ('IsPCInMissionTeam', 'I', 'pc', 'bool', 'O', ''),
    170: ('IsMissionTeamComplete', 'I', '', 'bool', 'I', 'FUN_00453cd0'),
    171: ('GetCampaignCurrent171', 'I', '', 'int', '?', 'Reads a current campaign value; unknown'),
    172: ('GetCampaignCurrent172', 'I', '', 'int', '?', 'Reads a current campaign value; unknown'),
    173: ('GetGameFlag57', 'I', '', 'bool', '?', '*(0x6c0b3c)+0x57; unknown'),
    174: ('HQMissionMethod', 'I', '', 'int', '?', 'Error text mentions "HQ mission"'),
    175: ('SetBeamMeLocation', 'I', 'int,location', 'void', 'I', 'Pairs with GetBeamMe'),
    176: ('SetCompanyNumber', 'I', 'soldier,int', 'void', 'O', ''),
    177: ('SetAlwaysAttentive', 'E', 'npc,bool', 'void', 'O', ''),
    178: ('WinBlazon', 'E', 'actor', 'void', 'O', ''),
    179: ('LoseBlazon', 'E', 'actor', 'void', 'O', ''),
    180: ('SetInvisible', 'E', 'actor,bool', 'void', 'O', ''),
    181: ('IsInvisible', 'E', 'actor', 'bool', 'O', ''),
    182: ('GetGateFlag8c', 'I', 'gate', 'bool', 'I', 'gate+0x8c (locked?)'),
    183: ('GetGateFlag8f', 'I', 'gate', 'bool', 'I', 'gate+0x8f'),
    184: ('GetGateFlag8e', 'I', 'gate', 'bool', 'I', 'gate+0x8e'),
    185: ('GetGateFlag8d', 'I', 'gate', 'bool', 'I', 'gate+0x8d'),
    186: ('SetGateFlag8c', 'I', 'gate,bool', 'void', 'I', 'gate+0x8c (used by LockDoor helpers)'),
    187: ('SetGateFlag8f', 'I', 'gate,bool', 'void', 'I', 'gate+0x8f'),
    188: ('SetGateFlag8e', 'I', 'gate,bool', 'void', 'I', 'gate+0x8e'),
    189: ('SetGateFlag8d', 'I', 'gate,bool', 'void', 'I', 'gate+0x8d'),
    190: ('SetObjectFieldB4', 'I', 'any,any,any', 'void', '?', 'Sets +0xb4; unknown'),
    191: ('SetDoorActivation', 'I', 'bool,gate', 'void', 'O', '"Door for activation not found"'),
    192: ('GetSelfObject', 'I', '', 'object', 'O', '*0x6c09ec (current object; used as scroll)'),
    193: ('GetScrollStatus', 'E', 'scroll', 'int', 'O', '0..3'),
    194: ('SetScrollStatus', 'E', 'scroll,int', 'void', 'O', '0..3'),
    195: ('GetCampaignValue', 'I', 'int', 'int', 'O', 'id 0..19'),
    196: ('SetCampaignCustomValue', 'I', 'int,int', 'void', 'O', ''),
    197: ('GetNPCCustomValue', 'I', 'npc,int', 'int', 'O', 'slot 0..9'),
    198: ('SetNPCCustomValue', 'I', 'npc,int,int', 'void', 'O', ''),
    199: ('SetProductionZone', 'I', 'int,location,int', 'void', 'I', 'Sherwood InitializeProductionZones'),
    200: ('AddProductionZonePoint', 'I', 'int,location', 'void', 'I', ''),
    201: ('GetBeamMe', 'I', 'int', 'pc', 'I', ''),
    202: ('DisplayPopupText', 'I', 'text', 'void', 'I', 'Immediate version of #203'),
    203: ('RecordDisplayPopupText', 'E', 'text', 'void', 'O', ''),
    204: ('GetNumberOfActorsInSector', 'E', 'zone', 'int', 'O', ''),
    205: ('GetActorInSector', 'E', 'zone,int', 'actor', 'O', ''),
    206: ('BitAnd', 'I', 'int,int', 'int', 'O', ''),
    207: ('BitOr', 'I', 'int,int', 'int', 'O', ''),
    208: ('BitXor', 'I', 'int,int', 'int', 'O', ''),
    209: ('HasPCAction', 'E', 'pc,action', 'bool', 'O', ''),
    210: ('HasAnyPCAction', 'E', 'action', 'bool', 'O', ''),
    211: ('GetMainPC', 'I', '', 'pc', 'I', 'First PC whose vfunc+0x168 is true'),
    212: ('RecordMoveNear', 'I', 'actor,location,style,int', 'bool', 'I', 'Sequence: move to within distance of location'),
    213: ('ComputeLocationBetween', 'E', 'location,location,float', 'location', 'O', 'Interpolated location (t)'),
    214: ('DeclareAsCombatTrainer', 'E', 'npc', 'void', 'O', ''),
    215: ('GetSpecialItem', 'I', 'int', 'object', 'I', 'Object with subtype 0x1a+i (0..6)'),
    216: ('GetNumberOfPCs', 'I', '', 'int', 'O', ''),
    217: ('GetPC', 'I', 'int', 'pc', 'O', ''),
    218: ('AddAsSubordinate', 'E', 'soldier,soldier', 'void', 'O', 'chief, subordinate'),
    219: ('RemoveAllSubordinates', 'E', 'soldier', 'void', 'O', ''),
    220: ('SwitchToAlertPath', 'E', 'npc', 'void', 'O', ''),
    221: ('IsActorRider', 'E', 'actor', 'bool', 'O', ''),
    222: ('IsUnblipped', 'E', 'actor', 'bool', 'O', ''),
    223: ('IsBlazonWon', 'I', 'actor', 'bool', 'I', 'Error text mentions LoseBlazon'),
    224: ('CreateRepulsivePoint', 'I', 'location,float,float,int', 'repulsor', 'I', ''),
    225: ('SetEngineValue4cc0', 'I', 'int', 'void', '?', 'Stores short in engine+0x4cc0 and updates NPCs; unknown'),
    226: ('RecordFreezeAll', 'E', 'bool', 'void', 'O', ''),
    227: ('RemoveRepulsivePoint', 'I', 'repulsor', 'void', 'I', 'FUN_004eca10'),
    228: ('SetEmoticon', 'I', 'npc,int,int', 'void', 'O', 'type, duration'),
    229: ('ConfiscateMoney', 'I', 'human', 'void', 'O', ''),
    230: ('AreAllPCsInside', 'I', 'zone', 'bool', 'O', ''),
    231: ('AreAllEnemiesInsideHS', 'E', 'zone', 'bool', 'O', ''),
    232: ('AddPCToGang', 'I', 'pc', 'void', 'I', ''),
    233: ('AttachScrollToNPC', 'I', 'npc,scroll', 'void', 'O', 'NULL scroll detaches'),
    234: ('AreAllBlazonsWon', 'I', '', 'bool', 'I', ''),
    235: ('IsBonusItemPickedUp', 'E', 'object', 'bool', 'O', ''),
    236: ('GetRansomMoney', 'E', '', 'int', 'O', ''),
    237: ('SetRansomMoney', 'E', 'int', 'void', 'O', ''),
    238: ('GetScreenValue1c', 'I', '', 'int', '?', 'Reads screen/camera +0x1c; unknown'),
    239: ('Debrief', 'I', '', 'void', 'O', 'Invokes script handler "Debrief"'),
    240: ('IsActorActive', 'E', 'actor', 'bool', 'O', ''),
    241: ('SetProfileExperiences', 'I', 'int,int,int', 'void', 'I', 'Profile variant of #242'),
    242: ('SetExperiences', 'E', 'pc,int,int', 'void', 'O', ''),
    243: ('RecordUnBlip', 'E', 'actor', 'bool', 'O', ''),
    244: ('SetPatchAnimationActive', 'I', 'patch,bool', 'void', 'I', 'patch+0x18 -> +0x12'),
    245: ('GetNumberOfLivingPCs', 'I', '', 'int', 'I', ''),
    246: ('AreAllLivingPCsInside', 'I', 'zone', 'bool', 'I', ''),
    247: ('TransformHandleTargetToTakeTarget', 'E', 'target', 'void', 'O', ''),
    248: ('IsPCSelected', 'E', 'pc', 'bool', 'O', ''),
    249: ('GetNumberOfSelectedPCs', 'I', '', 'int', 'I', ''),
    250: ('GetSelectedPC', 'E', 'int', 'pc', 'O', ''),
    251: ('PlayJingle6', 'I', '', 'void', 'I', 'FUN_005a88e0(6)'),
    252: ('MakePCCrouched', 'E', 'pc', 'void', 'O', ''),
    253: ('TestPCActionTable253', 'I', 'action', 'bool', '?', 'PC-action table test like #209/#210; unknown'),
    254: ('SetPatchFlagC', 'I', 'patch,bool', 'void', '?', 'Sets patch+0xc; unknown'),
    255: ('TestPCActionTable255', 'I', 'action', 'bool', '?', 'PC-action table test like #209/#210; unknown'),
    256: ('GetPCType', 'I', 'pc', 'int', 'O', 'Compares profile names (RobinTown, ...)'),
    257: ('SelectPC', 'I', 'pc,bool', 'void', 'O', 'NULL allowed'),
    258: ('HasAnyActionSelected', 'E', 'pc', 'bool', 'O', ''),
    259: ('GetActionState', 'I', 'human', 'int', 'O', ''),
    260: ('SetActionState', 'I', 'human,int', 'void', 'I', ''),
    261: ('GetCampaignFlag1c0', 'I', '', 'bool', '?', 'campaign+0x1c0; unknown'),
    262: ('ScreenEffect262', 'I', 'int', 'void', '?', 'Screen effect loop; unknown'),
    263: ('LinkTargetToPatch', 'E', 'target,anim', 'void', 'O', ''),
    264: ('ForbidNPCRemark', 'I', 'npc,int,bool', 'void', 'O', 'remark id < 120'),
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
        na, thunk_ret, th, im, _, _ = _NAT[i]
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
        na, ret, th, im, _, _ = _NAT[i]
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
