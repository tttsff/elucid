//! macOS ends an app that uses the microphone or the camera without saying why
//! in its Info.plist. Tauri merges `Info.plist` beside `tauri.conf.json`.

#[test]
fn the_macos_app_says_why_it_uses_the_microphone_and_the_camera() {
    let plist = include_str!("../Info.plist");
    for key in ["NSMicrophoneUsageDescription", "NSCameraUsageDescription"] {
        let at = plist
            .find(&format!("<key>{key}</key>"))
            .unwrap_or_else(|| panic!("{key} is missing"));
        let reason = plist[at..]
            .split("<string>")
            .nth(1)
            .and_then(|rest| rest.split("</string>").next())
            .unwrap_or_default();
        assert!(reason.len() > 20, "{key} needs a reason users can read");
    }
}
