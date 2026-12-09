//! AmpleFile's single-threaded entry point for a still-image AV1 packet.
use crate::include::dav1d::dav1d::Rav1dSettings;
use crate::include::dav1d::picture::{Dav1dPicture, Rav1dPicture};
use crate::src::c_arc::CArc;
use crate::src::c_box::CBox;
use crate::src::lib::{rav1d_close, rav1d_get_picture, rav1d_open, rav1d_send_data};

/// The caller must release the returned picture with `dav1d_picture_unref`.
/// Decode uses Rust calling conventions, so the caller can catch a panic.
pub fn decode(obus: &[u8], frame_size_limit: u32) -> Option<Dav1dPicture> {
    let settings = Rav1dSettings {
        n_threads: 1,
        max_frame_delay: 1,
        frame_size_limit,
        apply_grain: false,
        logger: None,
        ..Default::default()
    };
    let mut packet = CArc::wrap(CBox::from_box(Box::<[u8]>::from(obus)))
        .ok()?
        .into();
    let context = rav1d_open(&settings).ok()?;
    let mut picture = Rav1dPicture::default();
    let result = rav1d_send_data(&context, &mut packet)
        .and_then(|_| rav1d_get_picture(&context, &mut picture));
    rav1d_close(context);
    result.ok().map(|()| picture.into())
}
