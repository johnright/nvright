pub const ENV: &str = "NVRIGHT_ASKPASS";

#[cfg(not(windows))]
pub fn ask(_host: &str) -> i32 {
    1
}

#[cfg(windows)]
pub fn ask(host: &str) -> i32 {
    use windows::Win32::Security::Credentials::{
        CREDUI_FLAGS_ALWAYS_SHOW_UI, CREDUI_FLAGS_DO_NOT_PERSIST, CREDUI_FLAGS_GENERIC_CREDENTIALS,
        CREDUI_FLAGS_KEEP_USERNAME, CREDUI_INFOW, CredUIPromptForCredentialsW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
    use windows::core::{HSTRING, PCWSTR, w};

    let prompt = std::env::args().nth(1).unwrap_or_default();
    let text = HSTRING::from(prompt.trim());
    if prompt.contains("(yes/no") {
        let answer = unsafe { MessageBoxW(None, &text, w!("nvright"), MB_YESNO | MB_ICONQUESTION) };
        println!("{}", if answer == IDYES { "yes" } else { "no" });
        return 0;
    }

    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        pszMessageText: PCWSTR(text.as_ptr()),
        pszCaptionText: w!("nvright"),
        ..Default::default()
    };
    let target = HSTRING::from(format!("nvright ssh {host}"));
    let mut user = [0u16; 256];
    for (slot, c) in user.iter_mut().zip(host.encode_utf16().take(255)) {
        *slot = c;
    }
    let mut password = [0u16; 512];
    let err = unsafe {
        CredUIPromptForCredentialsW(
            Some(&info),
            &target,
            None,
            0,
            &mut user,
            &mut password,
            None,
            CREDUI_FLAGS_GENERIC_CREDENTIALS
                | CREDUI_FLAGS_ALWAYS_SHOW_UI
                | CREDUI_FLAGS_DO_NOT_PERSIST
                | CREDUI_FLAGS_KEEP_USERNAME,
        )
    };
    if err.is_err() {
        return 1;
    }
    let len = password.iter().position(|&c| c == 0).unwrap_or(0);
    println!("{}", String::from_utf16_lossy(&password[..len]));
    password.fill(0);
    0
}
