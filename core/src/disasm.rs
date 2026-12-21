//! Minimal mnemonic decoder mirroring the CPU's decode tree. Used to cross-check the
//! decoder against binutils, and for traces.

pub fn insn_len(b0: u8) -> u32 {
    match b0 & 0xf {
        0x8..=0xd => 2,
        0xe | 0xf => 4,
        _ => 3,
    }
}

pub fn mnemonic(insn: u32) -> &'static str {
    let op0 = insn & 0xf;
    let t = (insn >> 4) & 0xf;
    let s = (insn >> 8) & 0xf;
    let r = (insn >> 12) & 0xf;
    let op1 = (insn >> 16) & 0xf;
    let op2 = (insn >> 20) & 0xf;
    match op0 {
        0 => match op1 {
            0 => match op2 {
                0 => match r {
                    0 => match (t >> 2, t & 3) {
                        (0, 0) => "ill",
                        (2, 0) => "ret",
                        (2, 1) => "retw",
                        (2, 2) => "jx",
                        (3, 0) => "callx0",
                        (3, 1) => "callx4",
                        (3, 2) => "callx8",
                        (3, 3) => "callx12",
                        _ => "?",
                    },
                    1 => "movsp",
                    2 => match t {
                        0 => "isync",
                        1 => "rsync",
                        2 => "esync",
                        3 => "dsync",
                        8 => "excw",
                        0xc => "memw",
                        0xd => "extw",
                        0xf => "nop",
                        _ => "?",
                    },
                    3 => match t {
                        0 => match s {
                            0 => "rfe",
                            2 => "rfde",
                            4 => "rfwo",
                            5 => "rfwu",
                            _ => "?",
                        },
                        1 => "rfi",
                        _ => "?",
                    },
                    4 => "break",
                    5 => {
                        if s == 0 {
                            "syscall"
                        } else {
                            "simcall"
                        }
                    }
                    6 => "rsil",
                    7 => "waiti",
                    8 => "any4",
                    9 => "all4",
                    0xa => "any8",
                    0xb => "all8",
                    _ => "?",
                },
                1 => "and",
                2 => "or",
                3 => "xor",
                4 => match r {
                    0 => "ssr",
                    1 => "ssl",
                    2 => "ssa8l",
                    3 => "ssa8b",
                    4 => "ssai",
                    6 => "rer",
                    7 => "wer",
                    8 => "rotw",
                    0xe => "nsa",
                    0xf => "nsau",
                    _ => "?",
                },
                5 => "tlb",
                6 => match s {
                    0 => "neg",
                    1 => "abs",
                    _ => "?",
                },
                8 => "add",
                9 => "addx2",
                0xa => "addx4",
                0xb => "addx8",
                0xc => "sub",
                0xd => "subx2",
                0xe => "subx4",
                0xf => "subx8",
                _ => "?",
            },
            1 => match op2 {
                0 | 1 => "slli",
                2 | 3 => "srai",
                4 => "srli",
                6 => "xsr",
                8 => "src",
                9 => "srl",
                0xa => "sll",
                0xb => "sra",
                0xc => "mul16u",
                0xd => "mul16s",
                0xf => "imp",
                _ => "?",
            },
            2 => match op2 {
                0 => "andb",
                1 => "andbc",
                2 => "orb",
                3 => "orbc",
                4 => "xorb",
                6 => "saltu",
                7 => "salt",
                8 => "mull",
                0xa => "muluh",
                0xb => "mulsh",
                0xc => "quou",
                0xd => "quos",
                0xe => "remu",
                0xf => "rems",
                _ => "?",
            },
            3 => match op2 {
                0 => "rsr",
                1 => "wsr",
                2 => "sext",
                3 => "clamps",
                4 => "min",
                5 => "max",
                6 => "minu",
                7 => "maxu",
                8 => "moveqz",
                9 => "movnez",
                0xa => "movltz",
                0xb => "movgez",
                0xc => "movf",
                0xd => "movt",
                0xe => "rur",
                _ => "wur",
            },
            4 | 5 => "extui",
            8 => match op2 {
                0 => "lsx",
                1 => "lsxp",
                4 => "ssx",
                5 => "ssxp",
                _ => "?",
            },
            9 => match op2 {
                0 => "l32e",
                4 => "s32e",
                5 => "s32nb",
                _ => "?",
            },
            0xa => match op2 {
                0 => "add.s",
                1 => "sub.s",
                2 => "mul.s",
                4 => "madd.s",
                5 => "msub.s",
                6 => "maddn.s",
                7 => "divn.s",
                8 => "round.s",
                9 => "trunc.s",
                0xa => "floor.s",
                0xb => "ceil.s",
                0xc => "float.s",
                0xd => "ufloat.s",
                0xe => "utrunc.s",
                0xf => match t {
                    0 => "mov.s",
                    1 => "abs.s",
                    3 => "const.s",
                    4 => "rfr",
                    5 => "wfr",
                    6 => "neg.s",
                    7 => "div0.s",
                    8 => "recip0.s",
                    9 => "sqrt0.s",
                    0xa => "rsqrt0.s",
                    0xb => "nexp01.s",
                    0xc => "mksadj.s",
                    0xd => "mkdadj.s",
                    0xe => "addexp.s",
                    0xf => "addexpm.s",
                    _ => "?",
                },
                _ => "?",
            },
            0xb => match op2 {
                1 => "un.s",
                2 => "oeq.s",
                3 => "ueq.s",
                4 => "olt.s",
                5 => "ult.s",
                6 => "ole.s",
                7 => "ule.s",
                8 => "moveqz.s",
                9 => "movnez.s",
                0xa => "movltz.s",
                0xb => "movgez.s",
                0xc => "movf.s",
                0xd => "movt.s",
                _ => "?",
            },
            _ => "?",
        },
        1 => "l32r",
        2 => match r {
            0 => "l8ui",
            1 => "l16ui",
            2 => "l32i",
            4 => "s8i",
            5 => "s16i",
            6 => "s32i",
            7 => "cache",
            9 => "l16si",
            0xa => "movi",
            0xb => "l32ai",
            0xc => "addi",
            0xd => "addmi",
            0xe => "s32c1i",
            0xf => "s32ri",
            _ => "?",
        },
        3 => match r {
            0 => "lsi",
            4 => "ssi",
            8 => "lsip",
            0xc => "ssip",
            _ => "?",
        },
        4 => match (op2, op1) {
            (8, 0) => "ldinc",
            (9, 0) => "lddec",
            (0..=3, 8..=11) => "mula",
            (4..=7, _) => match op1 >> 2 {
                0 => "umul",
                1 => "mul",
                2 => "mula",
                _ => "muls",
            },
            _ => "pie",
        },
        5 => match (insn >> 4) & 3 {
            0 => "call0",
            1 => "call4",
            2 => "call8",
            _ => "call12",
        },
        6 => {
            let n = (insn >> 4) & 3;
            let m = (insn >> 6) & 3;
            match n {
                0 => "j",
                1 => ["beqz", "bnez", "bltz", "bgez"][m as usize],
                2 => ["beqi", "bnei", "blti", "bgei"][m as usize],
                _ => match m {
                    0 => "entry",
                    1 => match r {
                        0 => "bf",
                        1 => "bt",
                        8 => "loop",
                        9 => "loopnez",
                        0xa => "loopgtz",
                        _ => "?",
                    },
                    2 => "bltui",
                    _ => "bgeui",
                },
            }
        }
        7 => [
            "bnone", "beq", "blt", "bltu", "ball", "bbc", "bbci", "bbci", "bany", "bne", "bge", "bgeu",
            "bnall", "bbs", "bbsi", "bbsi",
        ][r as usize],
        8 => "l32i.n",
        9 => "s32i.n",
        0xa => "add.n",
        0xb => "addi.n",
        0xc => {
            if t & 8 == 0 {
                "movi.n"
            } else if t & 4 == 0 {
                "beqz.n"
            } else {
                "bnez.n"
            }
        }
        0xd => match r {
            0 => "mov.n",
            0xf => match t {
                0 => "ret.n",
                1 => "retw.n",
                2 => "break.n",
                3 => "nop.n",
                6 => "ill.n",
                _ => "?",
            },
            _ => "?",
        },
        _ => "pie",
    }
}
