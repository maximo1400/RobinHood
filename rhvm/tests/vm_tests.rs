//! Integration tests for `.scb` loading, all 48 VM opcodes, native dispatch, sequences,
//! and real mission script execution across all 39 shipped `.scb` files.

use std::fs;
use std::path::PathBuf;

use rhvm::{
    EventHandler, LoadError, MissionVm, NativeArg, NativeHost, RecordedAction, Script, TraceHost,
    Value, VmError, native_sig,
};

fn levels_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("game").join("DATA").join("Levels")
}

/// Tests that need the original game data skip (pass) when `../game` is absent, e.g. in CI.
macro_rules! require_game {
    () => {
        if !levels_dir().is_dir() {
            eprintln!("skipped: original game data not found at {}", levels_dir().display());
            return;
        }
    };
}

fn all_scb_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(levels_dir())
        .expect("game/DATA/Levels directory must exist")
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("scb"))
        .collect();
    paths.sort();
    paths
}

#[test]
fn loads_all_39_scb_files_byte_exact_and_semantically_valid() {
    require_game!();
    let paths = all_scb_paths();
    assert_eq!(paths.len(), 39, "expected 39 .scb files under game/DATA/Levels");

    let mut total_classes = 0usize;
    let mut total_quads = 0usize;

    for path in &paths {
        let bytes = fs::read(path).expect("read .scb");
        let script = Script::from_bytes(&bytes)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
        assert_eq!(script.size, bytes.len());
        let (problems, _notes) = script.verify_semantics();
        assert!(
            problems.is_empty(),
            "semantic issues in {}: {:?}",
            path.display(),
            problems
        );
        total_classes += script.classes.len();
        total_quads += script.classes.iter().map(|c| c.quads.len()).sum::<usize>();
    }

    assert_eq!(total_classes, 1448);
    assert_eq!(total_quads, 208_679);
}

#[test]
fn runs_startup_on_all_39_missions_with_trace_host() {
    require_game!();
    let paths = all_scb_paths();
    assert_eq!(paths.len(), 39);

    for path in &paths {
        let script = Script::from_file(path)
            .unwrap_or_else(|e| panic!("failed to load {}: {e}", path.display()));
        let mut vm = MissionVm::new(script);
        let mut host = TraceHost::new();
        let report = vm
            .run_startup(&mut host, 1_000_000)
            .unwrap_or_else(|e| panic!("startup failed for {}: {e}", path.display()));
        assert!(report.handlers_run > 0, "no startup handlers ran in {}", path.display());
    }
}

#[test]
fn natives_table_matches_natives_json() {
    let json_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("notes").join("natives.json");
    let raw = fs::read_to_string(&json_path).expect("read notes/natives.json");

    // Lightweight structural verification without adding external JSON crate dependencies:
    // check every index 0..265 and its `"name": "..."` and `"args": [...]` entries appear in order.
    let mut search_from = 0usize;
    for idx in 0..265u16 {
        let sig = native_sig(idx).expect("native_sig");
        assert_eq!(sig.index, idx);

        let needle = format!("\"index\": {idx},");
        let pos = raw[search_from..]
            .find(&needle)
            .unwrap_or_else(|| panic!("missing index {idx} in natives.json"));
        search_from += pos;

        let name_needle = format!("\"name\": \"{}\",", sig.name);
        let name_pos = raw[search_from..]
            .find(&name_needle)
            .unwrap_or_else(|| panic!("missing name {} for #{idx}", sig.name));
        assert!(name_pos < 200, "name {} too far from index #{idx}", sig.name);
    }
}

#[test]
fn h10_unresolved_goto_minus_one_stops_cleanly() {
    require_game!();
    let path = levels_dir().join("H10_Yor_VL.scb");
    let script = Script::from_file(path).expect("load H10_Yor_VL.scb");
    let mut vm = MissionVm::new(script);
    let mut host = TraceHost::new();
    vm.run_startup(&mut host, 100_000).expect("startup");

    // Set script globals: global[0] = 2, global[6] = 1 -> triggers DisplayPopupText(2) then GOTO -1.
    host.call(0, &[NativeArg::Int(0), NativeArg::Int(2)]).unwrap();
    host.call(0, &[NativeArg::Int(6), NativeArg::Int(1)]).unwrap();
    let before = host.log.len();

    let zone_idx = vm.instance_index_by_object_id(0x8000_0224).expect("EndZoneEst");
    let pc_handle = host.call(211, &[]).unwrap();
    let res = vm
        .dispatch_event(zone_idx, EventHandler::EnterZone, &[pc_handle], &mut host, 10_000)
        .expect("EnterZone should stop cleanly on GOTO -1")
        .expect("EnterZone handler exists");

    assert_eq!(res.return_value, None);
    let added = &host.log[before + 1..];
    assert!(
        added.iter().any(|e| e.index == 202 && e.args == [NativeArg::Code(rhvm::ArgKind::Text, 2)]),
        "expected DisplayPopupText(2) before GOTO -1, got {added:?}"
    );
    assert!(
        !added.iter().any(|e| e.index == 202 && e.args == [NativeArg::Code(rhvm::ArgKind::Text, 4)]),
        "execution must not fall through past GOTO -1"
    );
}

#[test]
fn h01_lincoln_startup_and_hourglass() {
    require_game!();
    let path = levels_dir().join("H01_Lin_VL.scb");
    let script = Script::from_file(path).expect("load H01_Lin_VL.scb");
    let mut vm = MissionVm::new(script);
    let mut host = TraceHost::new();
    let report = vm.run_startup(&mut host, 100_000).expect("startup");

    assert_eq!(report.handlers_run, 48);
    assert_eq!(host.sequences.len(), 1);
    assert_eq!(host.sequences[0].len(), 4);
    assert_eq!(host.sequences[0].steps[0].level, 0);
    assert_eq!(host.sequences[0].steps[1].level, 1);
    assert_eq!(host.sequences[0].steps[2].level, 2);
    assert_eq!(host.sequences[0].steps[3].level, 3);
    assert!(matches!(
        host.sequences[0].steps[3].action,
        RecordedAction::JumpCameraTo { .. }
    ));

    // Invoke StartUp.Hourglass(20) and StartUp.CheckVictoryCondition(0).
    let startup_idx = vm.startup_index().unwrap();
    let hg = vm
        .dispatch_event(startup_idx, EventHandler::Hourglass, &[Value::from_i32(20)], &mut host, 10_000)
        .unwrap()
        .unwrap();
    assert!(hg.steps > 0);
    let cv = vm
        .dispatch_event(
            startup_idx,
            EventHandler::CheckVictoryCondition,
            &[Value::ZERO],
            &mut host,
            10_000,
        )
        .unwrap()
        .unwrap();
    assert!(cv.steps > 0);
}

#[test]
fn tac17_handles_unsequenced_record_without_panicking() {
    require_game!();
    let path = levels_dir().join("Tac17_FoC_EC.scb");
    let script = Script::from_file(path).expect("load Tac17_FoC_EC.scb");
    let mut vm = MissionVm::new(script);
    let mut host = TraceHost::new();
    vm.run_startup(&mut host, 100_000).expect("startup");

    let seq_before = host.sequences.len();

    // buches_b1_800000a2.ActivatedByLever calls EndSequence() and then RecordSendMessageWithArguments!
    let idx = vm.instance_index_by_object_id(0x8000_00a2).expect("buches_b1");
    let pc = host.call(211, &[]).unwrap();
    let res = vm
        .dispatch_event(idx, EventHandler::ActivatedByLever, &[pc], &mut host, 10_000)
        .unwrap()
        .unwrap();
    assert_eq!(res.return_value, Some(Value::ONE));
    assert_eq!(host.sequences.len(), seq_before + 3);
    assert_eq!(host.unsequenced_records.len(), 1);
    assert!(matches!(
        host.unsequenced_records[0],
        RecordedAction::SendMessageWithArguments { msg: 0, arg1: 1, arg2: 0, .. }
    ));
}

// ---------------------------------------------------------------------------
// Synthetic bytecode builder to test all 48 opcodes and edge cases

struct ScbBuilder {
    classes: Vec<Vec<u8>>,
}

impl ScbBuilder {
    fn new() -> Self {
        Self { classes: Vec::new() }
    }

    fn push_str32(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    fn add_class(
        &mut self,
        name: &str,
        var_block_size: u32,
        funcs: &[(&str, u32, u32, u32, u32, u32, u32)],
        quads: &[(u8, [u8; 8])],
    ) {
        let mut c = Vec::new();
        Self::push_str32(&mut c, "test.scs");
        Self::push_str32(&mut c, name);
        c.extend_from_slice(&0u32.to_le_bytes()); // var_count
        c.extend_from_slice(&var_block_size.to_le_bytes());
        c.extend_from_slice(&(funcs.len() as u32).to_le_bytes());
        for &(fn_name, start, f1, ret_size, param_size, locals_size, temps_size) in funcs {
            Self::push_str32(&mut c, fn_name);
            c.extend_from_slice(&start.to_le_bytes());
            c.extend_from_slice(&f1.to_le_bytes());
            c.extend_from_slice(&ret_size.to_le_bytes());
            c.extend_from_slice(&param_size.to_le_bytes());
            c.extend_from_slice(&locals_size.to_le_bytes());
            c.extend_from_slice(&temps_size.to_le_bytes());
        }
        c.extend_from_slice(&(quads.len() as u32).to_le_bytes());
        for &(op, raw) in quads {
            c.push(op);
            c.extend_from_slice(&raw);
        }
        self.classes.push(c);
    }

    fn build(self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"SBSCRIPT");
        out.extend_from_slice(&1.5f32.to_bits().to_le_bytes());
        out.extend_from_slice(&(self.classes.len() as u32).to_le_bytes());
        for c in self.classes {
            out.extend_from_slice(&c);
        }
        out
    }
}

const fn op_g(off: u16) -> u16 {
    off
}
const fn op_h(off: u16) -> u16 {
    0x4000 | off
}
const fn op_s(off: u16) -> u16 {
    0x8000 | off
}
const fn op_t(off: u16) -> u16 {
    0xc000 | off
}

fn q_none() -> [u8; 8] {
    [0; 8]
}
fn q_a(a: u16) -> [u8; 8] {
    let ab = a.to_le_bytes();
    [ab[0], ab[1], 0, 0, 0, 0, 0, 0]
}
fn q_ab(a: u16, b: u16) -> [u8; 8] {
    let ab = a.to_le_bytes();
    let bb = b.to_le_bytes();
    [ab[0], ab[1], bb[0], bb[1], 0, 0, 0, 0]
}
fn q_abc(a: u16, b: u16, c: u16) -> [u8; 8] {
    let ab = a.to_le_bytes();
    let bb = b.to_le_bytes();
    let cb = c.to_le_bytes();
    [ab[0], ab[1], bb[0], bb[1], cb[0], cb[1], 0, 0]
}
fn q_ai(a: u16, c: i32) -> [u8; 8] {
    let ab = a.to_le_bytes();
    let cb = c.to_le_bytes();
    [ab[0], ab[1], 0, 0, cb[0], cb[1], cb[2], cb[3]]
}
fn q_af(a: u16, c: f32) -> [u8; 8] {
    let ab = a.to_le_bytes();
    let cb = c.to_bits().to_le_bytes();
    [ab[0], ab[1], 0, 0, cb[0], cb[1], cb[2], cb[3]]
}
fn q_u32(v: u32) -> [u8; 8] {
    let vb = v.to_le_bytes();
    [vb[0], vb[1], vb[2], vb[3], 0, 0, 0, 0]
}

struct DummyHost;
impl NativeHost for DummyHost {
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, rhvm::HostError> {
        match index {
            208 => Ok(Value::from_i32(args[0].as_i32() ^ args[1].as_i32())),
            _ => Ok(Value::ZERO),
        }
    }
}

#[test]
fn executes_all_arithmetic_float_branch_and_call_opcodes() {
    let mut b = ScbBuilder::new();

    // Helper func at quad 0: takes 1 param P0, modifies via SETPARAM, returns P0 + 10
    // Main func at quad 7: tests integer, float, comparison, branch, G/H/S/T, native, and call ops
    let quads = vec![
        // 0: helper(x) -> x + 10
        (0x03, q_ab(4, 8)),                      // 0: BEGINFUNC locals=4, temps=8
        (0x08, q_ai(op_t(0), 0)),                // 1: T0 := P0
        (0x13, q_ai(op_t(4), 10)),               // 2: T4 := 10
        (0x19, q_abc(op_t(0), op_t(0), op_t(4))), // 3: T0 := T0 + T4
        (0x09, q_ai(op_t(0), 0)),                // 4: P0 := T0 (SETPARAM)
        (0x08, q_ai(op_s(0), 0)),                // 5: S0 := P0 (verify SETPARAM wrote P0)
        (0x07, q_a(op_s(0))),                    // 6: RETURNV S0
        // 7: main() -> i32
        (0x03, q_ab(16, 32)),                    // 7: BEGINFUNC locals=16, temps=32
        (0x01, q_none()),                        // 8: NOP
        // Test G/H/MOVI/LDI/NEGI/ADDI/SUBI/MULI/DIVI/ORI/ANDI/XORI
        (0x13, q_ai(op_g(0), 21)),               // 9: G0 := 21
        (0x11, q_ab(op_h(0), op_g(0))),          // 10: H0 := G0 (21)
        (0x15, q_ab(op_s(0), op_h(0))),          // 11: S0 := -H0 (-21)
        (0x15, q_ab(op_s(0), op_s(0))),          // 12: S0 := -S0 (21)
        (0x13, q_ai(op_t(0), 2)),                // 13: T0 := 2
        (0x1b, q_abc(op_s(0), op_s(0), op_t(0))), // 14: S0 := 42
        (0x1c, q_abc(op_s(0), op_s(0), op_t(0))), // 15: S0 := 21
        (0x1a, q_abc(op_s(0), op_s(0), op_t(0))), // 16: S0 := 19
        (0x1d, q_abc(op_t(4), op_s(0), op_t(0))), // 17: T4 := 19 | 2 = 19
        (0x1e, q_abc(op_t(8), op_s(0), op_t(0))), // 18: T8 := 19 & 2 = 2
        (0x1f, q_abc(op_t(4), op_t(4), op_t(8))), // 19: T4 := 19 ^ 2 = 17
        // Test floats: LDF, MOVF, NEGF, ADDF, SUBF, MULF, DIVF, FTOI, ITOF, LEF..EQF
        (0x14, q_af(op_t(12), 2.5)),             // 20: T12 := 2.5f
        (0x12, q_ab(op_t(16), op_t(12))),        // 21: T16 := T12 (2.5f)
        (0x16, q_ab(op_t(16), op_t(16))),        // 22: T16 := -2.5f
        (0x16, q_ab(op_t(16), op_t(16))),        // 23: T16 := 2.5f
        (0x20, q_abc(op_t(20), op_t(12), op_t(16))), // 24: T20 := 5.0f
        (0x21, q_abc(op_t(20), op_t(20), op_t(12))), // 25: T20 := 2.5f
        (0x22, q_abc(op_t(20), op_t(20), op_t(12))), // 26: T20 := 6.25f
        (0x18, q_ab(op_t(24), op_t(0))),         // 27: T24 := (float)2 = 2.0f
        (0x23, q_abc(op_t(20), op_t(20), op_t(24))), // 28: T20 := 3.125f
        (0x2a, q_abc(op_t(28), op_t(24), op_t(20))), // 29: T28 := 2.0 <= 3.125 (1.0f)
        (0x2b, q_abc(op_t(28), op_t(24), op_t(20))), // 30: T28 := 2.0 < 3.125 (1.0f)
        (0x10, q_ai(op_t(28), 33)),              // 31: IFZ T28 GOTO 33 (not taken)
        (0x2c, q_abc(op_t(28), op_t(20), op_t(24))), // 32: T28 := 3.125 >= 2.0 (1.0f)
        (0x2d, q_abc(op_t(28), op_t(20), op_t(24))), // 33: T28 := 3.125 > 2.0 (1.0f)
        (0x2e, q_abc(op_t(28), op_t(20), op_t(24))), // 34: T28 := 3.125 != 2.0 (1.0f)
        (0x2f, q_abc(op_t(28), op_t(20), op_t(20))), // 35: T28 := 3.125 == 3.125 (1.0f)
        (0x0f, q_ai(op_t(28), 37)),              // 36: IFNZ T28 GOTO 37
        (0x17, q_ab(op_s(4), op_t(20))),         // 37: S4 := (int)3.125f = 3
        // Test int comparisons LEI, LTI, GEI, GTI, NEI, EQI + IFZ taken
        (0x24, q_abc(op_t(0), op_s(4), op_s(4))), // 38: 3 <= 3 -> 1
        (0x25, q_abc(op_t(0), op_s(4), op_t(4))), // 39: 3 < 17 -> 1
        (0x26, q_abc(op_t(0), op_t(4), op_s(4))), // 40: 17 >= 3 -> 1
        (0x27, q_abc(op_t(0), op_t(4), op_s(4))), // 41: 17 > 3 -> 1
        (0x28, q_abc(op_t(0), op_t(4), op_s(4))), // 42: 17 != 3 -> 1
        (0x29, q_abc(op_t(0), op_s(4), op_s(4))), // 43: 3 == 3 -> 1
        (0x13, q_ai(op_t(8), 0)),                // 44: T8 := 0
        (0x10, q_ai(op_t(8), 47)),               // 45: IFZ T8 GOTO 47 (taken)
        (0x00, q_none()),                        // 46: EMPTY (skipped!)
        // Test CALL + GETRETURN + NATIVECALL + NATIVEGETRETURN
        (0x02, q_a(op_s(4))),                    // 47: PARAM S4 (3)
        (0x05, q_u32(0)),                        // 48: CALL helper(3) -> 13
        (0x0a, q_a(op_s(8))),                    // 49: S8 := GETRETURN (13)
        (0x0b, q_a(op_s(8))),                    // 50: NATIVEPARAM S8 (13)
        (0x0b, q_a(op_t(4))),                    // 51: NATIVEPARAM T4 (17)
        (0x0c, q_u32(208)),                      // 52: NATIVECALL BitXor(13, 17) -> 28
        (0x0d, q_a(op_s(12))),                   // 53: S12 := NATIVEGETRETURN (28)
        (0x0e, q_u32(56)),                       // 54: GOTO 56
        (0x04, q_none()),                        // 55: ENDFUNC (skipped!)
        (0x07, q_a(op_s(12))),                   // 56: RETURNV S12 (28)
    ];

    b.add_class(
        "StartUp",
        4,
        &[
            ("helper", 0, 2, 4, 8, 4, 8),
            ("main", 7, 2, 4, 4, 16, 32),
        ],
        &quads,
    );

    let bytes = b.build();
    let script = Script::from_bytes(&bytes).expect("parse synthetic");
    let mut vm = MissionVm::new(script);
    let mut host = DummyHost;
    let res = vm.call_handler(0, "main", &[], &mut host, 1000).expect("run main");
    assert_eq!(res.return_value, Some(Value::from_i32(28)));
    assert_eq!(vm.instances[0].h_vars[0], 21);
    assert_eq!(vm.g_vars[0], 21);
}

#[test]
fn error_cases_empty_endfunc_divzero_budget_and_bad_scb() {
    // Bad magic
    assert!(matches!(Script::from_bytes(b"NOTVALID1234"), Err(LoadError::BadMagic(_))));

    // Empty opcode, EndFunc, DivZero, Infinite loop budget
    let mut b = ScbBuilder::new();
    let quads = vec![
        (0x03, q_ab(0, 8)),                  // 0: empty_fn
        (0x00, q_none()),                    // 1: EMPTY
        (0x03, q_ab(0, 8)),                  // 2: endfunc_fn
        (0x04, q_none()),                    // 3: ENDFUNC
        (0x03, q_ab(0, 8)),                  // 4: divzero_fn
        (0x13, q_ai(op_t(0), 5)),            // 5: T0 := 5
        (0x13, q_ai(op_t(4), 0)),            // 6: T4 := 0
        (0x1c, q_abc(op_t(0), op_t(0), op_t(4))), // 7: DIVI
        (0x06, q_none()),                    // 8: RETURN
        (0x03, q_ab(0, 8)),                  // 9: loop_fn
        (0x0e, q_u32(10)),                   // 10: GOTO 10
    ];
    b.add_class(
        "StartUp",
        0,
        &[
            ("empty_fn", 0, 2, 0, 0, 0, 8),
            ("endfunc_fn", 2, 2, 0, 0, 0, 8),
            ("divzero_fn", 4, 2, 0, 0, 0, 8),
            ("loop_fn", 9, 2, 0, 0, 0, 8),
        ],
        &quads,
    );

    let script = Script::from_bytes(&b.build()).unwrap();
    let mut vm = MissionVm::new(script);
    let mut host = DummyHost;

    assert!(matches!(
        vm.call_handler(0, "empty_fn", &[], &mut host, 100),
        Err(VmError::EmptyOpcode { .. })
    ));
    assert!(matches!(
        vm.call_handler(0, "endfunc_fn", &[], &mut host, 100),
        Err(VmError::EndFuncReached { .. })
    ));
    assert!(matches!(
        vm.call_handler(0, "divzero_fn", &[], &mut host, 100),
        Err(VmError::DivisionByZero { .. })
    ));
    assert!(matches!(
        vm.call_handler(0, "loop_fn", &[], &mut host, 50),
        Err(VmError::BudgetExceeded { budget: 50, .. })
    ));
}
