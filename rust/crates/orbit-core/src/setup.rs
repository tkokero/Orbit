use crate::profile::Profile;
use serde_json::{Value, json};

const INVALID_SETUP: &str = "Invalid setup state.";

fn parse_setup(input: &Value) -> Result<Value, String> {
    let step = input["step"]
        .as_f64()
        .filter(|step| step.fract() == 0.0 && (0.0..=5.0).contains(step))
        .ok_or(INVALID_SETUP)?;
    let status = input["status"]
        .as_str()
        .filter(|status| matches!(*status, "started" | "later" | "complete"))
        .ok_or(INVALID_SETUP)?;
    let mut setup = json!({"step":step as u8,"status":status});
    if input["schemaVersion"].as_f64() == Some(2.0) {
        setup["schemaVersion"] = json!(2);
    }
    Ok(setup)
}

impl Profile {
    pub fn setup_state(&self) -> Value {
        self.library
            .get("setup")
            .filter(|setup| setup.is_object())
            .cloned()
            .unwrap_or_else(|| json!({"step":0,"status":"new"}))
    }

    pub fn save_setup(&mut self, input: &Value) -> Result<Value, String> {
        let setup = parse_setup(input)?;
        let mut next = self.library.clone();
        next["setup"] = setup.clone();
        self.save_library(next)?;
        Ok(setup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let id = SERIAL.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("orbit-setup-{}-{id}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn read(&self, filename: &str) -> Value {
            serde_json::from_slice(&fs::read(self.0.join(filename)).unwrap()).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.0.join("library.json"));
            let backup = self.0.join("library.json.bak");
            let _ = fs::remove_file(&backup);
            let _ = fs::remove_dir(&backup);
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn fresh_profiles_use_the_electron_default() {
        let fixture = Fixture::new();
        let profile = Profile::open(&fixture.0).unwrap();
        assert_eq!(profile.setup_state(), json!({"step":0,"status":"new"}));
        assert!(!fixture.0.join("library.json").exists());
    }

    #[test]
    fn setup_accepts_legacy_steps_and_ignores_unknown_input_fields() {
        assert_eq!(
            parse_setup(&json!({"step":5.0,"status":"later","schemaVersion":2.0,"extra":true}))
                .unwrap(),
            json!({"step":5,"status":"later","schemaVersion":2})
        );
        assert_eq!(
            parse_setup(&json!({"step":0,"status":"complete","schemaVersion":"2"})).unwrap(),
            json!({"step":0,"status":"complete"})
        );
        for input in [
            Value::Null,
            json!({"step":"2","status":"later"}),
            json!({"step":2.5,"status":"started"}),
            json!({"step":-1,"status":"started"}),
            json!({"step":6,"status":"started"}),
            json!({"step":0,"status":"new"}),
            json!({"step":0,"status":"unknown"}),
        ] {
            assert_eq!(parse_setup(&input).unwrap_err(), INVALID_SETUP);
        }
    }

    #[test]
    fn saving_resume_state_preserves_existing_profile_fields_and_backup() {
        let fixture = Fixture::new();
        let before = json!({
            "version":1,
            "preferences":{"fixture":{"favorite":true}},
            "imports":[],
            "settings":{"offlineMode":true},
            "collections":["Co-op"],
            "setup":{"step":1,"status":"started"},
            "future":{"keep":true}
        });
        fs::write(fixture.0.join("library.json"), before.to_string()).unwrap();
        let mut profile = Profile::open(&fixture.0).unwrap();
        assert_eq!(profile.setup_state(), before["setup"]);

        let resumed = json!({"step":3,"status":"later","schemaVersion":2});
        assert_eq!(profile.save_setup(&resumed).unwrap(), resumed);
        assert_eq!(profile.setup_state(), resumed);
        let reopened = Profile::open(&fixture.0).unwrap();
        assert_eq!(reopened.setup_state(), resumed);
        let mut expected = before.clone();
        expected["setup"] = resumed;
        assert_eq!(reopened.library, expected);
        assert_eq!(fixture.read("library.json.bak"), before);
    }

    #[test]
    fn failed_save_keeps_current_setup_in_memory_and_on_disk() {
        let fixture = Fixture::new();
        let mut profile = Profile::open(&fixture.0).unwrap();
        let previous = json!({"step":1,"status":"started","schemaVersion":2});
        profile.save_setup(&previous).unwrap();
        fs::create_dir(fixture.0.join("library.json.bak")).unwrap();

        assert!(
            profile
                .save_setup(&json!({"step":2,"status":"later"}))
                .is_err()
        );
        assert_eq!(profile.setup_state(), previous);
        assert_eq!(fixture.read("library.json")["setup"], previous);
    }
}
