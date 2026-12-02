use feathercam_desktop::vcam::{FrameTransform, Rotation, VcamError, pack_unity_capture_header};

#[test]
fn transforms_every_rotation_flip_mirror_and_row_order() {
    let rgba: Vec<_> = (0..24).collect();
    for (rotation, dimensions, rotated) in [
        (Rotation::Deg0, (2, 3), [0, 1, 2, 3, 4, 5]),
        (Rotation::Deg90, (3, 2), [4, 2, 0, 5, 3, 1]),
        (Rotation::Deg180, (2, 3), [5, 4, 3, 2, 1, 0]),
        (Rotation::Deg270, (3, 2), [1, 3, 5, 0, 2, 4]),
    ] {
        for mirror_h in [false, true] {
            for flip_v in [false, true] {
                for bottom_up in [false, true] {
                    let transform = FrameTransform {
                        rotation,
                        mirror_h,
                        flip_v,
                        bottom_up,
                    };
                    assert_eq!(transform.output_dimensions(2, 3), dimensions);
                    let mut expected: Vec<_> = rotated
                        .chunks_exact(dimensions.0 as usize)
                        .map(<[_]>::to_vec)
                        .collect();
                    if mirror_h {
                        expected.iter_mut().for_each(|row| row.reverse());
                    }
                    if flip_v {
                        expected.reverse();
                    }
                    if bottom_up {
                        expected.reverse();
                    }
                    let expected: Vec<_> = expected
                        .into_iter()
                        .flatten()
                        .flat_map(|id| rgba[id * 4..id * 4 + 4].iter().copied())
                        .collect();
                    let mut output = vec![0; rgba.len()];
                    transform.apply(2, 3, &rgba, &mut output).unwrap();
                    assert_eq!(output, expected, "{transform:?}");
                }
            }
        }
    }
}

#[test]
fn rejects_invalid_transform_inputs() {
    let transform = FrameTransform::default();
    assert!(matches!(
        transform.apply(0, 2, &[], &mut []),
        Err(VcamError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        transform.apply(1, 1, &[0; 3], &mut [0; 4]),
        Err(VcamError::InvalidBufferLength {
            expected: 4,
            actual: 3
        })
    ));
    assert!(matches!(
        transform.apply(1, 1, &[0; 4], &mut [0; 5]),
        Err(VcamError::InvalidBufferLength {
            expected: 4,
            actual: 5
        })
    ));
}

#[test]
fn unity_capture_header_fields_are_little_endian() {
    assert_eq!(
        pack_unity_capture_header(0x0102_0304, 1920, 1080),
        [
            4, 3, 2, 1, 0x80, 7, 0, 0, 0x38, 4, 0, 0, 0x80, 7, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
            0, 0, 0xe8, 3, 0, 0,
        ]
    );
}

#[test]
fn portrait_header_requires_matching_consumer_dimensions() {
    let header = pack_unity_capture_header(0x0102_0304, 720, 1280);
    assert_eq!(&header[4..8], &720_i32.to_le_bytes());
    assert_eq!(&header[8..12], &1280_i32.to_le_bytes());
    assert_eq!(&header[20..24], &0_i32.to_le_bytes());
}
