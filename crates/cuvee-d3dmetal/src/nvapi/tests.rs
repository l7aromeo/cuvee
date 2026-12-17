use std::mem::offset_of;
use std::ptr;

use super::*;

/// The sizes and places NVIDIA's `nvapi.h` gives for 64-bit programs.
#[test]
fn structures_are_laid_out_as_nvapi_has_them() {
    assert_eq!(size_of::<BuildInputs>(), 32);
    assert_eq!(offset_of!(BuildInputs, geometries), 24);
    assert_eq!(size_of::<BuildDesc>(), 56);
    assert_eq!(offset_of!(BuildDesc, inputs), 8);
    assert_eq!(offset_of!(BuildParams, desc), 8);
    assert_eq!(offset_of!(BuildParams, report), 24);
    assert_eq!(offset_of!(PrebuildParams, info), 16);
    assert_eq!(size_of::<UsageCount>(), 12);
    assert_eq!(size_of::<ArrayInputs>(), 40);
    assert_eq!(offset_of!(ArrayInputs, usage), 8);
    assert_eq!(size_of::<ArrayPrebuildInfo>(), 16);
    assert_eq!(size_of::<ArrayBuildDesc>(), 56);
    assert_eq!(size_of::<Report>(), 16);
    assert_eq!(offset_of!(ArrayBuildParams, report), 24);
    assert_eq!(offset_of!(ArrayRelocateParams, array), 8);
    assert_eq!(offset_of!(ArrayPostbuildParams, array), 24);
    assert_eq!(size_of::<WriteImmediate>(), 16);
}

#[test]
fn a_version_is_the_size_and_the_first_revision() {
    assert_eq!(version::<BuildParams>(), 0x1_0020);
    assert_eq!(version::<PrebuildParams>(), 0x1_0018);
    assert_eq!(version::<ArrayPrebuildParams>(), 0x1_0018);
    assert_eq!(version::<ArrayBuildParams>(), 0x1_0020);
    assert_eq!(version::<ArrayRelocateParams>(), 0x1_0010);
    assert_eq!(version::<ArrayPostbuildParams>(), 0x1_0020);
}

#[test]
fn each_call_is_found_by_its_own_id() {
    for (id, call) in [
        (0xe24e_ad45, Call::Build),
        (0x8d02_5b77, Call::Prebuild),
        (0x4726_d180, Call::ArrayPrebuild),
        (0x814f_8d11, Call::ArrayBuild),
        (0x0425_c538, Call::ArrayRelocate),
        (0x1d9a_39b6, Call::ArrayPostbuild),
    ] {
        assert_eq!(Call::with_id(id), Some(call));
    }
    assert_eq!(Call::with_id(0xb9f6_faff), None);
}

#[test]
fn each_call_has_its_own_name() {
    let mut names = Call::ALL.map(Call::name).to_vec();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Call::ALL.len());
    assert!(names.iter().all(|name| name.len() > 10), "{names:?}");
}

/// Apple's D3DMetal as it is: the two geometry calls and no other.
fn apple(call: Call) -> bool {
    matches!(call, Call::Build | Call::Prebuild)
}

#[test]
fn the_library_is_needed_where_only_the_geometry_calls_are_answered() {
    assert!(needed(apple));
}

#[test]
fn any_other_set_of_answers_leaves_d3dmetal_alone() {
    for changed in Call::ALL {
        assert!(
            !needed(|call| apple(call) != (call == changed)),
            "{changed:?}"
        );
    }
    assert!(!needed(|_| true));
    assert!(!needed(|_| false));
}

#[test]
fn a_missing_pointer_is_refused_as_one() {
    let refusal = Refusal::missing("no inputs");
    assert_eq!((refusal.status, refusal.why), (Status(-14), "no inputs"));
}

#[test]
fn the_answers_have_nvapis_values() {
    let values = [
        Status::OK,
        Status::ERROR,
        Status::INVALID_ARGUMENT,
        Status::INCOMPATIBLE_STRUCT_VERSION,
        Status::INVALID_POINTER,
        Status::INVALID_COMBINATION,
    ]
    .map(|status| status.0);
    assert_eq!(values, [0, -1, -5, -9, -14, -103]);
}

#[test]
fn only_the_version_the_library_knows_is_read() {
    assert_eq!(check_version::<ArrayBuildParams>(0x1_0020), Ok(()));
    for version in [0, 0x1_0018, 0x2_0020] {
        let refused = check_version::<ArrayBuildParams>(version);
        let status = refused.map_err(|refusal| refusal.status);
        assert_eq!(status, Err(Status::INCOMPATIBLE_STRUCT_VERSION));
    }
}

fn status(checked: Result<(), Refusal>) -> Status {
    checked.map_or_else(|refusal| refusal.status, |()| Status::OK)
}

#[test]
fn a_size_query_needs_a_description_and_a_place() {
    let whole = ArrayPrebuildParams {
        version: 0,
        pad: 0,
        inputs: ptr::dangling(),
        info: ptr::dangling_mut(),
    };
    assert_eq!(status(whole.check()), Status::OK);
    let no_inputs = ArrayPrebuildParams {
        inputs: ptr::null(),
        ..whole
    };
    assert_eq!(status(no_inputs.check()), Status::INVALID_POINTER);
    let no_info = ArrayPrebuildParams {
        info: ptr::null_mut(),
        ..whole
    };
    assert_eq!(status(no_info.check()), Status::INVALID_POINTER);
}

#[test]
fn counted_groups_need_their_description() {
    let inputs = |groups, usage| ArrayInputs {
        flags: 0,
        groups,
        usage,
        input: 0,
        descs: 0,
        desc_stride: 0,
    };
    assert_eq!(status(inputs(1, ptr::dangling()).check()), Status::OK);
    assert_eq!(status(inputs(0, ptr::null()).check()), Status::OK);
    assert_eq!(
        status(inputs(1, ptr::null()).check()),
        Status::INVALID_POINTER
    );
}

#[test]
fn a_build_needs_a_description_and_a_place_for_each_report() {
    let params = |desc, reports, report| ArrayBuildParams {
        version: 0,
        pad: 0,
        desc,
        reports,
        reports_pad: 0,
        report,
    };
    let desc = ptr::dangling();
    assert_eq!(status(params(desc, 1, ptr::dangling()).check()), Status::OK);
    assert_eq!(status(params(desc, 0, ptr::null()).check()), Status::OK);
    let no_desc = params(ptr::null(), 0, ptr::null());
    assert_eq!(status(no_desc.check()), Status::INVALID_POINTER);
    let no_place = params(desc, 1, ptr::null());
    assert_eq!(status(no_place.check()), Status::INVALID_COMBINATION);
}

#[test]
fn a_size_report_needs_a_description_and_the_arrays_it_counts() {
    let params = |desc, arrays, array| ArrayPostbuildParams {
        version: 0,
        pad: 0,
        desc,
        arrays,
        arrays_pad: 0,
        array,
    };
    let desc = ptr::dangling();
    assert_eq!(status(params(desc, 1, ptr::dangling()).check()), Status::OK);
    assert_eq!(status(params(desc, 0, ptr::null()).check()), Status::OK);
    let no_desc = params(ptr::null(), 0, ptr::null());
    assert_eq!(status(no_desc.check()), Status::INVALID_POINTER);
    let no_arrays = params(desc, 1, ptr::null());
    assert_eq!(status(no_arrays.check()), Status::INVALID_POINTER);
}
