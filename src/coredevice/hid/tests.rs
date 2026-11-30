use super::*;

#[test]
fn touch_report_layout_matches_the_hid_descriptor() {
    let report = touch_report(TOUCH_CONTACT, 0x1234, 0xffff, 0xaabb_ccdd_eeff_0011);
    assert_eq!(report.len(), 58);
    assert_eq!(&report[..4], &[0x09, 1, 5, TOUCH_CONTACT]);
    assert_eq!(&report[4..6], &0x1234u16.to_le_bytes());
    assert_eq!(&report[6..8], &0xffffu16.to_le_bytes());
    assert_eq!(report[40], 2);
    assert_eq!(&report[44..50], &0xaabb_ccdd_eeff_0011u64.to_le_bytes()[..6]);
}

#[test]
fn varint_and_protobuf_helpers_are_stable() {
    let mut out = Vec::new();
    pb_uint(&mut out, 1, 300);
    assert_eq!(out, vec![0x08, 0xac, 0x02]);
    let mut out = Vec::new();
    pb_bytes(&mut out, 3, b"hi");
    assert_eq!(out, vec![0x1a, 0x02, b'h', b'i']);
}

#[test]
fn media_blobs_have_a_binary_plist_header() {
    let blob = offer(5, &screen_blob(1, ntp_now())).unwrap();
    assert!(blob.starts_with(b"bplist00"), "expected a binary plist");
}
