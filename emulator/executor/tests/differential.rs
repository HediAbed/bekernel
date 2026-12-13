use kwemu_executor::kinds::missing_translations;
use kwemu_executor::suite::{Suite, run};

const DEFAULT_PROGRAMS_PER_CAPS: u64 = 300;
const SIZE_VARIABLE: &str = "KWEMU_EXECUTOR_PROGRAMS_PER_CAPS";
const FIRST_VARIABLE: &str = "KWEMU_EXECUTOR_FIRST";

fn variable(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

#[test]
#[expect(clippy::print_stdout, reason = "the opt-in size reports what it ran")]
fn compiled_modules_agree_with_the_interpreter_on_generated_programs() {
    let suite = Suite {
        programs_per_caps: variable(SIZE_VARIABLE, DEFAULT_PROGRAMS_PER_CAPS),
        first: variable(FIRST_VARIABLE, 0),
    };
    match run(&suite) {
        Ok(report) => {
            println!("{report}");
            if suite.programs_per_caps >= DEFAULT_PROGRAMS_PER_CAPS {
                let missing = missing_translations(&report.activity.translated);
                assert!(missing.is_empty(), "kinds the JIT translates but no program exercised: {missing:?}");
            }
        }
        Err(error) => panic!("{error}"),
    }
}
