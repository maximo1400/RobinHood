//! Loading, all opcodes, native calls and sequences, on synthetic code and on the 39 shipped scripts.

use std::path::PathBuf;

use rhvm::{
    ArgKind, Fault, HostError, LoadError, MissionVm, NATIVES, NativeArg, NativeHost, NestedCall, RecordedAction,
    Script, TraceHost, Value, VmError,
};

/// The shipped scripts; `None` (the test passes) when the game data is absent.
fn levels_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../game/DATA/Levels");
    if !dir.is_dir() {
        eprintln!("skipped: original game data not found at {}", dir.display());
    }
    Some(dir).filter(|d| d.is_dir())
}

/// A mission after its startup handlers, and the number of those.
fn started(mission: &str) -> Option<(MissionVm, TraceHost, usize)> {
    let data = std::fs::read(levels_dir()?.join(mission)).unwrap();
    let mut vm = MissionVm::new(Script::from_bytes(&data).unwrap());
    let mut host = TraceHost::default();
    let (handlers, _) = vm.run_startup(&mut host, 1_000_000).unwrap_or_else(|e| panic!("{mission}: {e}"));
    Some((vm, host, handlers))
}

#[test]
fn loads_and_starts_all_39_missions() {
    let Some(dir) = levels_dir() else { return };
    let names = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
    let (mut scripts, mut classes, mut quads) = (0, 0, 0);
    for name in names.filter(|n| n.ends_with(".scb")) {
        let (vm, _, handlers) = started(&name).unwrap();
        assert!(handlers > 0, "{name}");
        scripts += 1;
        classes += vm.script.classes.len();
        quads += vm.script.classes.iter().map(|c| c.quads.len()).sum::<usize>();
    }
    assert_eq!((scripts, classes, quads), (39, 1448, 208_679));
}

#[test]
fn h10_unresolved_goto_minus_one_stops_cleanly() {
    let Some((mut vm, mut host, _)) = started("H10_Yor_VL.scb") else { return };
    // These script globals lead to DisplayPopupText(2) and then GOTO -1; #4 follows it.
    for (global, value) in [(0, 2), (6, 1)] {
        host.call(0, &[NativeArg::Int(global), NativeArg::Int(value)]).unwrap();
    }
    let before = host.log.len();
    let zone = vm.script.classes.iter().rposition(|c| c.object_id() == Some(0x8000_0224)).unwrap();
    let pc = host.call(211, &[]).unwrap();
    let res = vm.call_handler(zone, "EnterZone", &[pc], &mut host, 10_000).unwrap();
    assert_eq!(res.return_value, None);
    let popup = |text| {
        host.log[before..].iter().any(|e| e.index == 202 && e.args == [NativeArg::Code(ArgKind::Text, text)])
    };
    assert!(popup(2) && !popup(4));
}

#[test]
fn h01_lincoln_startup_and_hourglass() {
    let Some((mut vm, mut host, handlers)) = started("H01_Lin_VL.scb") else { return };
    assert_eq!(handlers, 48);
    let [sequence] = &host.sequences[..] else { panic!("{:?}", host.sequences) };
    assert_eq!(sequence.steps.iter().map(|s| s.level).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(matches!(sequence.steps[3].action, RecordedAction::JumpCameraTo { .. }));
    let startup = vm.startup_index().unwrap();
    for (handler, arg) in [("Hourglass", 20), ("CheckVictoryCondition", 0)] {
        assert!(vm.call_handler(startup, handler, &[Value::from_i32(arg)], &mut host, 10_000).unwrap().steps > 0);
    }
}

/// `buches_b1_800000a2.ActivatedByLever` calls `EndSequence` and then `RecordSendMessageWithArguments`.
#[test]
fn tac17_records_outside_a_sequence() {
    let Some((mut vm, mut host, _)) = started("Tac17_FoC_EC.scb") else { return };
    let before = host.sequences.len();
    let pc = host.call(211, &[]).unwrap();
    let class = vm.script.classes.iter().rposition(|c| c.object_id() == Some(0x8000_00a2)).unwrap();
    let res = vm.call_handler(class, "ActivatedByLever", &[pc], &mut host, 10_000).unwrap();
    assert_eq!(res.return_value, Some(Value(1)));
    assert_eq!(host.sequences.len(), before + 3);
    assert!(matches!(
        host.unsequenced_records[..],
        [RecordedAction::SendMessageWithArguments { msg: 0, arg1: 1, arg2: 0, .. }]
    ));
}

#[test]
fn recorded_actions_match_the_native_table() {
    assert!(NATIVES.iter().enumerate().all(|(i, n)| usize::from(n.index) == i));
    for &index in RecordedAction::NATIVES {
        let kinds = NATIVES[usize::from(index)].args;
        let args: Vec<_> = kinds.iter().zip(1..).map(|(&k, raw)| NativeArg::from_raw(k, raw)).collect();
        assert_eq!(RecordedAction::from_native(index, &args).unwrap().to_native(), (index, args));
    }
}

/// One instruction: opcode and the four 16-bit halves of its operands.
type Code = (u8, [u16; 4]);

const fn op(op: u8, a: u16, b: u16, c: u16) -> Code {
    (op, [a, b, c, 0])
}

/// Operand `a` and a 32-bit value.
const fn imm(op: u8, a: u16, value: u32) -> Code {
    (op, [a, 0, value as u16, (value >> 16) as u16])
}

/// A script with the class `StartUp`; functions are (name, start, parameters), all returning a value.
fn script(var_block_size: u32, funcs: &[(&str, u32, u32)], code: &[Code]) -> Script {
    let mut out = b"SBSCRIPT".to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let text = |out: &mut Vec<u8>, s: &str| {
        word(out, s.len() as u32);
        out.extend(s.as_bytes());
    };
    word(&mut out, 1.5f32.to_bits());
    word(&mut out, 1);
    text(&mut out, "test.scs");
    text(&mut out, "StartUp");
    for v in [0, var_block_size, funcs.len() as u32] {
        word(&mut out, v);
    }
    for &(name, start, params) in funcs {
        text(&mut out, name);
        for v in [start, 2, 4, 4 + 4 * params, 0, 0] {
            word(&mut out, v);
        }
    }
    word(&mut out, code.len() as u32);
    for (op, halves) in code {
        out.push(*op);
        out.extend(halves.iter().flat_map(|h| h.to_le_bytes()));
    }
    Script::from_bytes(&out).unwrap()
}

/// Operands: global, class, local and temporary variables by byte offset.
const G0: u16 = 0;
const H0: u16 = 0x4000;
const S0: u16 = 0x8000;
const S4: u16 = 0x8004;
const S8: u16 = 0x8008;
const S12: u16 = 0x800c;
const fn t(offset: u16) -> u16 {
    0xc000 | offset
}

struct XorHost;
impl NativeHost for XorHost {
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError> {
        Ok(Value(if index == 208 { args[0].raw_u32() ^ args[1].raw_u32() } else { 0 }))
    }
}

#[test]
fn executes_all_opcodes() {
    #[rustfmt::skip]
    let code = [
        // helper(x) = x + 10
        op(0x03, 4, 8, 0),                // 0: BEGINFUNC
        imm(0x08, t(0), 0),               // 1: T0 := P0
        imm(0x13, t(4), 10),              // 2: T4 := 10
        op(0x19, t(0), t(0), t(4)),       // 3: T0 := T0 + T4
        imm(0x09, t(0), 0),               // 4: P0 := T0
        imm(0x08, S0, 0),                 // 5: S0 := P0
        op(0x07, S0, 0, 0),               // 6: RETURNV S0
        // main()
        op(0x03, 16, 32, 0),              // 7: BEGINFUNC
        op(0x01, 0, 0, 0),                // 8: NOP
        imm(0x13, G0, 21),                // 9: G0 := 21
        op(0x11, H0, G0, 0),              // 10: H0 := G0
        op(0x15, S0, H0, 0),              // 11: S0 := -21
        op(0x15, S0, S0, 0),              // 12: S0 := 21
        imm(0x13, t(0), 2),               // 13: T0 := 2
        op(0x1b, S0, S0, t(0)),           // 14: S0 := 42
        op(0x1c, S0, S0, t(0)),           // 15: S0 := 21
        op(0x1a, S0, S0, t(0)),           // 16: S0 := 19
        op(0x1d, t(4), S0, t(0)),         // 17: T4 := 19 | 2 = 19
        op(0x1e, t(8), S0, t(0)),         // 18: T8 := 19 & 2 = 2
        op(0x1f, t(4), t(4), t(8)),       // 19: T4 := 19 ^ 2 = 17
        imm(0x14, t(12), 2.5f32.to_bits()), // 20: T12 := 2.5
        op(0x12, t(16), t(12), 0),        // 21: T16 := 2.5
        op(0x16, t(16), t(16), 0),        // 22: T16 := -2.5
        op(0x16, t(16), t(16), 0),        // 23: T16 := 2.5
        op(0x20, t(20), t(12), t(16)),    // 24: T20 := 5.0
        op(0x21, t(20), t(20), t(12)),    // 25: T20 := 2.5
        op(0x22, t(20), t(20), t(12)),    // 26: T20 := 6.25
        op(0x18, t(24), t(0), 0),         // 27: T24 := 2.0
        op(0x23, t(20), t(20), t(24)),    // 28: T20 := 3.125
        op(0x2a, t(28), t(24), t(20)),    // 29: T28 := 2.0 <= 3.125
        op(0x2b, t(28), t(24), t(20)),    // 30: T28 := 2.0 < 3.125
        imm(0x10, t(28), 46),             // 31: IFZ T28 (not taken)
        op(0x2c, t(28), t(20), t(24)),    // 32: T28 := 3.125 >= 2.0
        op(0x2d, t(28), t(20), t(24)),    // 33: T28 := 3.125 > 2.0
        op(0x2e, t(28), t(20), t(24)),    // 34: T28 := 3.125 != 2.0
        op(0x2f, t(28), t(20), t(20)),    // 35: T28 := 3.125 == 3.125
        imm(0x0f, t(28), 37),             // 36: IFNZ T28
        op(0x17, S4, t(20), 0),           // 37: S4 := 3
        op(0x24, t(0), S4, S4),           // 38: 3 <= 3
        op(0x25, t(0), S4, t(4)),         // 39: 3 < 17
        op(0x26, t(0), t(4), S4),         // 40: 17 >= 3
        op(0x27, t(0), t(4), S4),         // 41: 17 > 3
        op(0x28, t(0), t(4), S4),         // 42: 17 != 3
        op(0x29, t(0), S4, S4),           // 43: 3 == 3
        imm(0x13, t(8), 0),               // 44: T8 := 0
        imm(0x10, t(8), 47),              // 45: IFZ T8 (taken)
        op(0x00, 0, 0, 0),                // 46: EMPTY (skipped)
        op(0x02, S4, 0, 0),               // 47: PARAM 3
        op(0x05, 0, 0, 0),                // 48: CALL helper
        op(0x0a, S8, 0, 0),               // 49: S8 := 13
        op(0x0b, S8, 0, 0),               // 50: NATIVEPARAM 13
        op(0x0b, t(4), 0, 0),             // 51: NATIVEPARAM 17
        op(0x0c, 208, 0, 0),              // 52: NATIVECALL BitXor
        op(0x0d, S12, 0, 0),              // 53: S12 := 28
        op(0x0e, 56, 0, 0),               // 54: GOTO 56
        op(0x04, 0, 0, 0),                // 55: ENDFUNC (skipped)
        op(0x07, S12, 0, 0),              // 56: RETURNV S12
    ];
    let mut vm = MissionVm::new(script(4, &[("helper", 0, 1), ("main", 7, 0)], &code));
    let res = vm.call_handler(0, "main", &[], &mut XorHost, 1000).unwrap();
    assert_eq!(res.return_value, Some(Value(28)));
    assert_eq!((vm.instances[0].h_vars[0], vm.g_vars[0]), (21, 21));
}

#[test]
fn errors() {
    assert!(matches!(Script::from_bytes(b"NOTVALID1234"), Err(LoadError::BadMagic(_))));
    let code = [
        op(0x00, 0, 0, 0), // 0: EMPTY
        op(0x04, 0, 0, 0), // 1: ENDFUNC
        op(0x03, 0, 8, 0), // 2: BEGINFUNC
        op(0x1c, t(0), t(0), t(4)), // 3: DIVI 0 / 0
        op(0x0e, 4, 0, 0), // 4: GOTO 4
    ];
    let funcs = [("empty", 0, 0), ("end", 1, 0), ("divide", 2, 0), ("endless", 4, 0)];
    let mut vm = MissionVm::new(script(0, &funcs, &code));
    let mut fault = |name| match vm.call_handler(0, name, &[], &mut XorHost, 50) {
        Err(VmError::Fault { fault, .. }) => fault,
        other => panic!("{other:?}"),
    };
    assert!(matches!(fault("empty"), Fault::EmptyOpcode));
    assert!(matches!(fault("end"), Fault::EndFuncReached));
    assert!(matches!(fault("divide"), Fault::DivisionByZero));
    assert!(matches!(fault("endless"), Fault::BudgetExceeded { budget: 50 }));
}

/// #108 runs `FilterAIEvent` of class 0 with its 2nd and 3rd arguments; the result is whether it returned non-zero.
#[derive(Default)]
struct NestHost {
    results: Vec<Result<Option<Value>, String>>,
}
impl NativeHost for NestHost {
    fn call(&mut self, _index: u16, _args: &[NativeArg]) -> Result<Value, HostError> {
        Ok(Value::ZERO)
    }
    fn nested_call(&mut self, index: u16, args: &[NativeArg]) -> Option<NestedCall> {
        let args = args[1..].iter().map(|a| Value(a.raw_u32())).collect();
        (index == 108).then_some(NestedCall { class_index: 0, func_name: "FilterAIEvent", args })
    }
    fn nested_return(&mut self, _index: u16, result: Result<Option<Value>, VmError>) -> Value {
        let ret = result.as_ref().map_or(0, |v| v.map_or(0, |v| v.0));
        self.results.push(result.map_err(|e| e.to_string()));
        Value(u32::from(ret != 0))
    }
}

/// A native runs a handler of the script inside the running one (`0x578690` → `FUN_004032a0`); both see the
/// same class variables, and a handler that keeps calling itself this way stops at the nesting limit.
#[test]
fn native_runs_a_nested_handler() {
    #[rustfmt::skip]
    let code = [
        // FilterAIEvent(a, b): H0 := a; return a + b
        op(0x03, 4, 4, 0),                // 0: BEGINFUNC
        imm(0x08, t(0), 0),               // 1: T0 := P0
        op(0x11, H0, t(0), 0),            // 2: H0 := T0
        imm(0x08, S0, 4),                 // 3: S0 := P1
        op(0x19, S0, S0, t(0)),           // 4: S0 := a + b
        op(0x07, S0, 0, 0),               // 5: RETURNV S0
        // main(): H0 := 5; S4 := #108(0, 7, 9); return H0 + S4
        op(0x03, 8, 4, 0),                // 6: BEGINFUNC
        imm(0x13, H0, 5),                 // 7: H0 := 5
        imm(0x13, t(0), 0),               // 8
        op(0x0b, t(0), 0, 0),             // 9: NATIVEPARAM 0
        imm(0x13, t(0), 7),               // 10
        op(0x0b, t(0), 0, 0),             // 11: NATIVEPARAM 7
        imm(0x13, t(0), 9),               // 12
        op(0x0b, t(0), 0, 0),             // 13: NATIVEPARAM 9
        op(0x0c, 108, 0, 0),              // 14: NATIVECALL CallFilterAIEvent
        op(0x0d, S4, 0, 0),               // 15: S4 := 1
        op(0x19, S0, H0, S4),             // 16: S0 := 7 + 1
        op(0x07, S0, 0, 0),               // 17: RETURNV S0
    ];
    let mut vm = MissionVm::new(script(4, &[("FilterAIEvent", 0, 2), ("main", 6, 0)], &code));
    let mut host = NestHost::default();
    let res = vm.call_handler(0, "main", &[], &mut host, 1000).unwrap();
    assert_eq!(res.return_value, Some(Value(8)));
    assert_eq!(host.results, [Ok(Some(Value(16)))]);
    assert_eq!(vm.instances[0].h_vars[0], 7);

    #[rustfmt::skip]
    let code = [
        // FilterAIEvent(a, b): return #108(0, a, b)
        op(0x03, 0, 4, 0),                // 0: BEGINFUNC
        op(0x0b, t(0), 0, 0),             // 1: NATIVEPARAM 0
        imm(0x08, t(0), 0),               // 2: T0 := P0
        op(0x0b, t(0), 0, 0),             // 3: NATIVEPARAM a
        imm(0x08, t(0), 4),               // 4: T0 := P1
        op(0x0b, t(0), 0, 0),             // 5: NATIVEPARAM b
        op(0x0c, 108, 0, 0),              // 6: NATIVECALL
        op(0x0d, t(0), 0, 0),             // 7: T0 := result
        op(0x07, t(0), 0, 0),             // 8: RETURNV T0
    ];
    let mut vm = MissionVm::new(script(0, &[("FilterAIEvent", 0, 2)], &code));
    let mut host = NestHost::default();
    let res = vm.call_handler(0, "FilterAIEvent", &[Value(1), Value(2)], &mut host, 10_000).unwrap();
    assert_eq!(res.return_value, Some(Value(0)));
    assert_eq!(host.results.len(), 8);
    assert!(host.results[0].as_ref().is_err_and(|e| e.contains("call stack depth exceeded 8")), "{:?}", host.results);
}
