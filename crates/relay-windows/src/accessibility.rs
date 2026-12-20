use windows::{
    Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
    core::BOOL,
};

/// Reads the user's Windows animation effects preference.
#[allow(unsafe_code)]
pub fn prefers_reduced_motion() -> bool {
    let mut enabled = BOOL::default();
    // SAFETY: This query writes one BOOL to the supplied pointer during the call.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    }
    .is_err()
        || !enabled.as_bool()
}
