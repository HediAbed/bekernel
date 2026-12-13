use device_kit::fake::FakeHost;

use crate::device::{BackendAnswer, Environment, Gpu};
use crate::effect::{Effect, Mode};
use crate::formats::Formats;
use crate::limits::{MAX_BACKING_ENTRIES, MAX_HOST_BYTES, MAX_RESOURCES, MAX_TOTAL_BACKING_ENTRIES};
use crate::size::Size;
use crate::step::{Completion, Disposition, Need, Progress, Step};
use crate::wire::{
    self, BACKING_HEADER_BYTES, Fields, HEADER_BYTES, Rect, ResponseType, command_type, put_u32,
};

const MEMORY: u64 = 1 << 20;
const DIRECT_FORMAT: u32 = 2;
const SWAPPED_FORMAT: u32 = 67;
const UNKNOWN_FORMAT: u32 = 9;
const SIZE: Size = Size { width: 1280.0, height: 800.0, dpi: Some(96.0) };
const ENVIRONMENT: Environment = Environment { memory_size: MEMORY, capset_count: 0.0 };
const BACKEND_ENVIRONMENT: Environment = Environment { memory_size: MEMORY, capset_count: 2.0 };
const NODATA: u32 = ResponseType::NoData as u32;

const PATTERN_PERIOD: usize = 251;

fn guest() -> FakeHost {
    let mut host = FakeHost::with_memory(usize::try_from(MEMORY).unwrap());
    host.memory = (0..host.memory.len()).map(|index| u8::try_from(index % PATTERN_PERIOD).unwrap()).collect();
    host
}

fn command(gpu: &mut Gpu, bytes: &[u8], environment: &Environment) -> Step {
    gpu.command(bytes, environment, &mut guest())
}

fn resume(gpu: &mut Gpu, environment: &Environment) -> Step {
    gpu.resume(environment, &mut guest())
}

fn memory_bytes(address: u64, length: usize) -> Vec<u8> {
    let start = usize::try_from(address).unwrap();
    guest().memory[start..start + length].to_vec()
}

fn host_image(gpu: &Gpu, resource: u32) -> Vec<u8> {
    gpu.host_view(resource).unwrap().to_vec()
}

fn gpu(has_backend: bool) -> Gpu {
    Gpu::new(Formats::from_words(&[DIRECT_FORMAT, 0, 1, 2, SWAPPED_FORMAT, 2, 1, 0]), has_backend)
}

fn request(kind: u32, fields: &[u32]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER_BYTES];
    put_u32(&mut bytes, 0, kind);
    for field in fields {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes
}

fn attach_request(resource: u32, entries: &[(u64, u32)]) -> Vec<u8> {
    let mut bytes =
        request(command_type::RESOURCE_ATTACH_BACKING, &[resource, u32::try_from(entries.len()).unwrap()]);
    assert_eq!(bytes.len(), BACKING_HEADER_BYTES);
    for (address, length) in entries {
        bytes.extend_from_slice(&address.to_le_bytes());
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
    }
    bytes
}

fn scanout_request(rect: [u32; 4], scanout: u32, resource: u32) -> Vec<u8> {
    request(command_type::SET_SCANOUT, &[rect[0], rect[1], rect[2], rect[3], scanout, resource])
}

fn transfer_request(rect: [u32; 4], offset: u64, resource: u32) -> Vec<u8> {
    let (low, high) = (u32::try_from(offset & 0xffff_ffff).unwrap(), u32::try_from(offset >> 32).unwrap());
    request(command_type::TRANSFER_TO_HOST_2D, &[rect[0], rect[1], rect[2], rect[3], low, high, resource, 0])
}

fn flush_request(resource: u32) -> Vec<u8> {
    request(command_type::RESOURCE_FLUSH, &[0, 0, 4, 4, resource, 0])
}

fn create(gpu: &mut Gpu, id: u32, format: u32, width: u32, height: u32) -> Step {
    command(gpu, &request(command_type::RESOURCE_CREATE_2D, &[id, format, width, height]), &ENVIRONMENT)
}

fn done(step: Step) -> Completion {
    match step.progress {
        Progress::Done(completion) => completion,
        Progress::Need(need) => panic!("unexpected need {need:?}"),
    }
}

fn answer_type(completion: &Completion) -> u32 {
    match &completion.disposition {
        Disposition::Respond(bytes) => Fields::require(bytes, 0).unwrap().u32_at(0),
        Disposition::Backend => panic!("handed to the backend"),
    }
}

fn type_of(step: Step) -> u32 {
    answer_type(&done(step))
}

fn run(gpu: &mut Gpu, bytes: &[u8]) -> Completion {
    done(command(gpu, bytes, &ENVIRONMENT))
}

fn ready_scanout(gpu: &mut Gpu, width: u32, height: u32) -> Completion {
    assert_eq!(type_of(create(gpu, 1, DIRECT_FORMAT, width, height)), NODATA);
    assert_eq!(run(gpu, &attach_request(1, &[(4096, width * height * 4)])).effects, Vec::new());
    run(gpu, &scanout_request([0, 0, width, height], 0, 1))
}

#[test]
fn counts_a_command_and_answers_a_short_one_with_an_invalid_parameter() {
    let mut gpu = gpu(false);
    let completion = run(&mut gpu, &[0; HEADER_BYTES - 1]);
    assert_eq!(answer_type(&completion), ResponseType::InvalidParameter as u32);
    assert_eq!((gpu.stats().commands, gpu.stats().errors), (1, 1));
}

#[test]
fn creates_resources_and_refuses_bad_ids_formats_and_sizes() {
    let mut gpu = gpu(false);
    assert_eq!(type_of(create(&mut gpu, 5, DIRECT_FORMAT, 16384, 1)), NODATA);
    assert_eq!(type_of(create(&mut gpu, 5, DIRECT_FORMAT, 4, 4)), ResponseType::InvalidResource as u32);
    assert_eq!(type_of(create(&mut gpu, 0, DIRECT_FORMAT, 4, 4)), ResponseType::InvalidResource as u32);
    assert_eq!(type_of(create(&mut gpu, 6, UNKNOWN_FORMAT, 4, 4)), ResponseType::InvalidParameter as u32);
    assert_eq!(type_of(create(&mut gpu, 6, DIRECT_FORMAT, 0, 4)), ResponseType::InvalidParameter as u32);
    assert_eq!(type_of(create(&mut gpu, 6, DIRECT_FORMAT, 4, 16385)), ResponseType::InvalidParameter as u32);
    assert_eq!(gpu.resource_count(), 1);
}

#[test]
fn checks_a_taken_id_before_the_format() {
    let mut gpu = gpu(false);
    create(&mut gpu, 5, DIRECT_FORMAT, 4, 4);
    assert_eq!(type_of(create(&mut gpu, 5, UNKNOWN_FORMAT, 0, 0)), ResponseType::InvalidResource as u32);
}

#[test]
fn asks_for_the_size_before_it_answers_display_info_and_remembers_it() {
    let mut gpu = gpu(false);
    let bytes = request(command_type::GET_DISPLAY_INFO, &[]);
    let step = command(&mut gpu, &bytes, &ENVIRONMENT);
    assert_eq!(step.progress, Progress::Need(Need::Size { edid: false }));
    assert_eq!(gpu.told(), None);
    gpu.supply_size(SIZE, Vec::new());
    let completion = done(resume(&mut gpu, &ENVIRONMENT));
    assert_eq!(answer_type(&completion), ResponseType::DisplayInfo as u32);
    assert_eq!(gpu.told(), Some(SIZE));
    assert_eq!(gpu.stats().commands, 1);
}

#[test]
fn refuses_an_edid_of_another_scanout_without_asking_for_a_size() {
    let mut gpu = gpu(false);
    let completion = run(&mut gpu, &request(command_type::GET_EDID, &[1, 0]));
    assert_eq!(answer_type(&completion), ResponseType::InvalidScanout as u32);
    let short = run(&mut gpu, &request(command_type::GET_EDID, &[0]));
    assert_eq!(answer_type(&short), ResponseType::InvalidParameter as u32);
}

#[test]
fn answers_an_edid_with_the_block_the_glue_made_and_leaves_the_told_size_alone() {
    let mut gpu = gpu(false);
    let step = command(&mut gpu, &request(command_type::GET_EDID, &[0, 0]), &ENVIRONMENT);
    assert_eq!(step.progress, Progress::Need(Need::Size { edid: true }));
    gpu.supply_size(SIZE, vec![7; 128]);
    let completion = done(resume(&mut gpu, &ENVIRONMENT));
    assert_eq!(answer_type(&completion), ResponseType::Edid as u32);
    assert_eq!(gpu.told(), None);
}

#[test]
fn keeps_the_previous_backing_when_a_new_one_leaves_the_guest_memory() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    run(&mut gpu, &attach_request(1, &[(100, 8)]));
    let outside = run(&mut gpu, &attach_request(1, &[(MEMORY - 2, 4)]));
    assert_eq!(answer_type(&outside), ResponseType::InvalidParameter as u32);
    assert_eq!(gpu.backing_of(1).map(|backing| backing.entries().len()), Some(1));
    run(&mut gpu, &request(command_type::RESOURCE_DETACH_BACKING, &[1, 0]));
    assert_eq!(gpu.backing_of(1), None);
}

#[test]
fn answers_backing_commands_for_unknown_resources_with_an_invalid_resource() {
    let mut gpu = gpu(false);
    assert_eq!(answer_type(&run(&mut gpu, &attach_request(3, &[]))), ResponseType::InvalidResource as u32);
    let detach = request(command_type::RESOURCE_DETACH_BACKING, &[3, 0]);
    assert_eq!(answer_type(&run(&mut gpu, &detach)), ResponseType::InvalidResource as u32);
    let unref = request(command_type::RESOURCE_UNREF, &[3, 0]);
    assert_eq!(answer_type(&run(&mut gpu, &unref)), ResponseType::InvalidResource as u32);
}

#[test]
fn fills_the_host_copy_and_shows_it_when_a_resource_is_first_scanned_out() {
    let mut gpu = gpu(false);
    let completion = ready_scanout(&mut gpu, 4, 2);
    let show = Effect::ShowResource { resource: 1, mode: Mode { width: 4, height: 2, stride: 16 }, start: 0 };
    assert_eq!(completion.effects, vec![show]);
    assert_eq!(host_image(&gpu, 1), memory_bytes(4096, 32));
    assert_eq!((gpu.stats().transfer_bytes, gpu.host_bytes()), (32, 32));
    assert_eq!(gpu.scanout_mode(), Some(Mode { width: 4, height: 2, stride: 16 }));
}

#[test]
fn tells_the_display_nothing_when_the_same_scanout_is_set_again() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    let again = run(&mut gpu, &scanout_request([0, 0, 4, 2], 0, 1));
    assert_eq!(again.effects, Vec::new());
    let moved = run(&mut gpu, &scanout_request([1, 1, 2, 1], 0, 1));
    let show =
        Effect::ShowResource { resource: 1, mode: Mode { width: 2, height: 1, stride: 16 }, start: 20 };
    assert_eq!(moved.effects, vec![show]);
}

#[test]
fn clears_the_display_when_the_scanout_is_disabled() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    let off = run(&mut gpu, &scanout_request([0, 0, 0, 0], 0, 1));
    assert_eq!(
        (off.effects, answer_type(&Completion { effects: Vec::new(), disposition: off.disposition })),
        (vec![Effect::ClearDisplay], NODATA)
    );
    assert_eq!(gpu.scanout_mode(), None);
    let again = run(&mut gpu, &scanout_request([0, 0, 4, 2], 0, 0));
    assert_eq!(again.effects, Vec::new());
}

#[test]
fn refuses_a_scanout_that_does_not_exist_or_leaves_its_resource() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    assert_eq!(
        answer_type(&run(&mut gpu, &scanout_request([0, 0, 4, 4], 1, 1))),
        ResponseType::InvalidScanout as u32
    );
    assert_eq!(
        answer_type(&run(&mut gpu, &scanout_request([2, 0, 3, 4], 0, 1))),
        ResponseType::InvalidParameter as u32
    );
    assert_eq!(
        answer_type(&run(&mut gpu, &scanout_request([0, 0, 4, 4], 0, 9))),
        ResponseType::InvalidResource as u32
    );
}

#[test]
fn copies_only_into_a_resource_that_has_been_scanned_out() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    run(&mut gpu, &attach_request(1, &[(4096, 64)]));
    let before = run(&mut gpu, &transfer_request([0, 0, 4, 4], 0, 1));
    assert_eq!((before.effects, gpu.stats().transfers, gpu.stats().transfer_bytes), (Vec::new(), 1, 0));
    assert_eq!(gpu.host_view(1), None);
    run(&mut gpu, &scanout_request([0, 0, 4, 4], 0, 1));
    run(&mut gpu, &attach_request(1, &[(8192, 64)]));
    let after = run(&mut gpu, &transfer_request([1, 1, 2, 2], 20, 1));
    assert_eq!(after.effects, Vec::new());
    let mut expected = memory_bytes(4096, 64);
    expected[20..28].copy_from_slice(&memory_bytes(8212, 8));
    expected[36..44].copy_from_slice(&memory_bytes(8228, 8));
    assert_eq!(host_image(&gpu, 1), expected);
    assert_eq!((gpu.stats().transfers, gpu.stats().transfer_bytes), (2, 64 + 16));
}

#[test]
fn stages_a_resource_in_another_byte_order_and_converts_each_row() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, SWAPPED_FORMAT, 2, 2);
    run(&mut gpu, &attach_request(1, &[(4096, 16)]));
    run(&mut gpu, &scanout_request([0, 0, 2, 2], 0, 1));
    let source = memory_bytes(4096, 16);
    let expected: Vec<u8> = source.chunks(4).flat_map(|pixel| [pixel[2], pixel[1], pixel[0], 0xff]).collect();
    assert_eq!(host_image(&gpu, 1), expected);
}

#[test]
fn refuses_a_transfer_that_leaves_its_resource_before_counting_it() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    let completion = run(&mut gpu, &transfer_request([3, 0, 2, 1], 0, 1));
    assert_eq!(answer_type(&completion), ResponseType::InvalidParameter as u32);
    assert_eq!(gpu.stats().transfers, 0);
    assert_eq!(
        answer_type(&run(&mut gpu, &transfer_request([0, 0, 1, 1], 0, 7))),
        ResponseType::InvalidResource as u32
    );
}

#[test]
fn counts_a_flush_only_of_the_scanout_resource() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    create(&mut gpu, 2, DIRECT_FORMAT, 4, 4);
    assert_eq!(run(&mut gpu, &flush_request(2)).effects, Vec::new());
    let shown = run(&mut gpu, &flush_request(1));
    assert_eq!(shown.effects, vec![Effect::Flush(Rect { x: 0, y: 0, width: 4, height: 4 })]);
    assert_eq!(answer_type(&run(&mut gpu, &flush_request(9))), ResponseType::InvalidResource as u32);
    assert_eq!(gpu.stats().flushes, 1);
}

#[test]
fn clears_the_display_and_the_host_copy_when_the_scanout_resource_goes() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    let gone = run(&mut gpu, &request(command_type::RESOURCE_UNREF, &[1, 0]));
    assert_eq!(gone.effects, vec![Effect::ClearDisplay, Effect::Forget(1)]);
    assert_eq!((gpu.resource_count(), gpu.host_bytes(), gpu.scanout_mode()), (1, 0, None));
    gpu.forget(1);
    assert_eq!((gpu.resource_count(), gpu.backing_entries()), (0, 0));
}

#[test]
fn answers_what_it_does_not_know_with_an_unspecified_error_unless_a_backend_takes_it() {
    let mut without = gpu(false);
    let unknown = request(0x0207, &[]);
    assert_eq!(answer_type(&run(&mut without, &unknown)), ResponseType::Unspecified as u32);
    let mut with = gpu(true);
    assert_eq!(run(&mut with, &unknown).disposition, Disposition::Backend);
    assert_eq!((with.stats().backend, with.stats().errors), (1, 0));
}

#[test]
fn checks_a_capset_index_against_the_count_the_backend_reports() {
    let mut with = gpu(true);
    let info = request(command_type::GET_CAPSET_INFO, &[1, 0]);
    assert_eq!(
        command(&mut with, &info, &BACKEND_ENVIRONMENT).progress,
        Progress::Done(Completion { effects: Vec::new(), disposition: Disposition::Backend })
    );
    let beyond = request(command_type::GET_CAPSET_INFO, &[2, 0]);
    assert_eq!(
        answer_type(&done(command(&mut with, &beyond, &BACKEND_ENVIRONMENT))),
        ResponseType::InvalidParameter as u32
    );
    assert_eq!(answer_type(&run(&mut gpu(false), &info)), ResponseType::InvalidParameter as u32);
}

#[test]
fn scans_out_a_backend_resource_once_the_backend_has_named_its_size() {
    let mut gpu = gpu(true);
    let bytes = scanout_request([0, 0, 640, 480], 0, 9);
    let step = command(&mut gpu, &bytes, &ENVIRONMENT);
    assert_eq!(step.progress, Progress::Need(Need::BackendResource { id: 9 }));
    gpu.supply_backend_resource(BackendAnswer::Found { width: 800.0, height: 600.0 });
    let completion = done(resume(&mut gpu, &ENVIRONMENT));
    let show = Effect::ShowBackend { mode: Mode { width: 640, height: 480, stride: 2560 } };
    assert_eq!((completion.effects, completion.disposition), (vec![show], Disposition::Backend));
    assert_eq!(gpu.scanout_mode(), Some(Mode { width: 640, height: 480, stride: 2560 }));
    let flush = run(&mut gpu, &flush_request(9));
    assert_eq!(flush.effects.len(), 1);
    assert_eq!(gpu.stats().flushes, 1);
}

#[test]
fn refuses_a_backend_scanout_the_backend_does_not_know_or_that_leaves_its_size() {
    let mut gpu = gpu(true);
    let bytes = scanout_request([0, 0, 640, 480], 0, 9);
    command(&mut gpu, &bytes, &ENVIRONMENT);
    gpu.supply_backend_resource(BackendAnswer::Unknown);
    assert_eq!(answer_type(&done(resume(&mut gpu, &ENVIRONMENT))), ResponseType::InvalidResource as u32);
    command(&mut gpu, &bytes, &ENVIRONMENT);
    gpu.supply_backend_resource(BackendAnswer::Found { width: 639.0, height: 480.0 });
    assert_eq!(answer_type(&done(resume(&mut gpu, &ENVIRONMENT))), ResponseType::InvalidParameter as u32);
    assert_eq!(gpu.scanout_mode(), None);
}

#[test]
fn tells_a_scanout_without_a_backend_to_the_backend_when_it_is_disabled() {
    let mut gpu = gpu(true);
    let off = run(&mut gpu, &scanout_request([0, 0, 0, 0], 0, 0));
    assert_eq!(off.disposition, Disposition::Backend);
}

#[test]
fn drops_a_backend_scanout_when_a_resource_of_the_model_takes_the_display() {
    let mut gpu = gpu(true);
    command(&mut gpu, &scanout_request([0, 0, 640, 480], 0, 9), &ENVIRONMENT);
    gpu.supply_backend_resource(BackendAnswer::Found { width: 640.0, height: 480.0 });
    resume(&mut gpu, &ENVIRONMENT);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    let shown = run(&mut gpu, &scanout_request([0, 0, 4, 4], 0, 1));
    assert_eq!(shown.effects.len(), 1);
    assert_eq!(gpu.scanout_mode(), Some(Mode { width: 4, height: 4, stride: 16 }));
}

#[test]
fn forgets_everything_the_driver_set_up_when_reset() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    gpu.flow.defer();
    let effects = gpu.reset();
    assert_eq!(effects, vec![Effect::ClearDisplay]);
    assert_eq!((gpu.resource_count(), gpu.scanout_mode(), gpu.flow.pending()), (0, None, 0));
    assert_eq!(gpu.config(0), wire::config(0, 0));
}

#[test]
fn counts_a_failure_the_glue_reports_as_an_unspecified_error() {
    let mut gpu = gpu(false);
    command(&mut gpu, &request(command_type::GET_DISPLAY_INFO, &[]), &ENVIRONMENT);
    let response = gpu.fail();
    assert_eq!(Fields::require(&response, 0).unwrap().u32_at(0), ResponseType::Unspecified as u32);
    assert_eq!(gpu.stats().errors, 1);
    assert_eq!(
        answer_type(&Completion {
            effects: Vec::new(),
            disposition: done(resume(&mut gpu, &ENVIRONMENT)).disposition
        }),
        ResponseType::Unspecified as u32
    );
}

#[test]
fn raises_the_display_event_when_the_wanted_size_changes_and_clears_it_on_write() {
    let mut gpu = gpu(false);
    assert!(!gpu.display_changed(SIZE, false));
    command(&mut gpu, &request(command_type::GET_DISPLAY_INFO, &[]), &ENVIRONMENT);
    gpu.supply_size(SIZE, Vec::new());
    resume(&mut gpu, &ENVIRONMENT);
    assert!(!gpu.display_changed(SIZE, false));
    assert!(gpu.display_changed(Size { width: 800.0, ..SIZE }, false));
    assert_eq!(gpu.config(3)[0], 1);
    gpu.config_write(4.0, &[1, 0, 0, 0]);
    assert_eq!(gpu.config(3)[0], 0);
    assert!(gpu.display_changed(SIZE, true));
    gpu.config_write(0.0, &[1, 0, 0, 0]);
    gpu.config_write(4.0, &[1, 0, 0]);
    assert_eq!(gpu.config(3)[0], 1);
}

#[test]
fn names_what_only_the_host_holds_that_a_snapshot_would_lose() {
    let mut gpu = gpu(false);
    assert_eq!(gpu.held(""), "");
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    assert_eq!(gpu.held(""), "virtio-gpu resources");
    assert_eq!(gpu.held("virtio-gpu contexts"), "virtio-gpu resources, virtio-gpu contexts");
    assert_eq!(gpu.held("a virtio-gpu resources b"), "a virtio-gpu resources b");
    gpu.flow.defer();
    assert_eq!(gpu.blocker(""), "virtio-gpu commands, virtio-gpu resources");
    assert_eq!(Gpu::features(0x18), 0x1a);
}

const OUT_OF_MEMORY: u32 = ResponseType::OutOfMemory as u32;
const WIDE_ENTRY_BYTES: usize = 16;
const LARGEST_SIDE: u32 = 16384;

fn zero_entries(count: usize) -> Vec<(u64, u32)> {
    vec![(0, 0); count]
}

#[test]
fn answers_out_of_memory_when_a_resource_is_created_past_the_resource_cap() {
    let mut gpu = gpu(false);
    let mut nothing = FakeHost::with_memory(0);
    let mut make = |gpu: &mut Gpu, id: u32| {
        let bytes = request(command_type::RESOURCE_CREATE_2D, &[id, DIRECT_FORMAT, 1, 1]);
        type_of(gpu.command(&bytes, &ENVIRONMENT, &mut nothing))
    };
    for id in 1..=u32::try_from(MAX_RESOURCES).unwrap() {
        assert_eq!(make(&mut gpu, id), NODATA);
    }
    let extra = u32::try_from(MAX_RESOURCES).unwrap() + 1;
    assert_eq!(make(&mut gpu, extra), OUT_OF_MEMORY);
    assert_eq!(gpu.resource_count(), MAX_RESOURCES);
    assert_eq!(type_of(create(&mut gpu, 1, DIRECT_FORMAT, 1, 1)), ResponseType::InvalidResource as u32);
}

#[test]
fn answers_out_of_memory_for_a_backing_with_more_entries_than_a_resource_has_pages() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, 4, 4);
    let largest = run(&mut gpu, &attach_request(1, &zero_entries(MAX_BACKING_ENTRIES)));
    assert_eq!(answer_type(&largest), NODATA);
    assert_eq!(gpu.backing_entries(), MAX_BACKING_ENTRIES);
    let past = run(&mut gpu, &attach_request(1, &zero_entries(MAX_BACKING_ENTRIES + 1)));
    assert_eq!(answer_type(&past), OUT_OF_MEMORY);
    assert_eq!(gpu.backing_of(1).map(|backing| backing.entries().len()), Some(MAX_BACKING_ENTRIES));
    let hostile = request(command_type::RESOURCE_ATTACH_BACKING, &[1, u32::MAX]);
    assert_eq!(answer_type(&run(&mut gpu, &hostile)), OUT_OF_MEMORY);
}

#[test]
fn bounds_the_entries_all_resources_hold_together_and_frees_them_with_the_backing() {
    let mut gpu = gpu(false);
    let resources = u32::try_from(MAX_TOTAL_BACKING_ENTRIES / MAX_BACKING_ENTRIES).unwrap();
    for id in 1..=resources + 1 {
        create(&mut gpu, id, DIRECT_FORMAT, 4, 4);
    }
    for id in 1..=resources {
        assert_eq!(
            answer_type(&run(&mut gpu, &attach_request(id, &zero_entries(MAX_BACKING_ENTRIES)))),
            NODATA
        );
    }
    assert_eq!(gpu.backing_entries(), MAX_TOTAL_BACKING_ENTRIES);
    let one = attach_request(resources + 1, &zero_entries(1));
    assert_eq!(answer_type(&run(&mut gpu, &one)), OUT_OF_MEMORY);
    let replaced = run(&mut gpu, &attach_request(1, &zero_entries(1)));
    assert_eq!(answer_type(&replaced), NODATA);
    assert_eq!(answer_type(&run(&mut gpu, &one)), NODATA);
    run(&mut gpu, &request(command_type::RESOURCE_DETACH_BACKING, &[2, 0]));
    gpu.forget(3);
    assert_eq!(gpu.backing_entries(), MAX_TOTAL_BACKING_ENTRIES - 3 * MAX_BACKING_ENTRIES + 2);
}

#[test]
fn a_backing_request_never_needs_more_bytes_than_the_request_limit() {
    let largest = attach_request(1, &zero_entries(MAX_BACKING_ENTRIES));
    assert_eq!(largest.len(), crate::limits::max_request_bytes());
    assert_eq!(largest.len(), BACKING_HEADER_BYTES + MAX_BACKING_ENTRIES * WIDE_ENTRY_BYTES);
}

#[test]
fn answers_out_of_memory_instead_of_a_host_copy_beyond_the_cap() {
    let mut gpu = gpu(false);
    create(&mut gpu, 1, DIRECT_FORMAT, LARGEST_SIDE, LARGEST_SIDE);
    let wanted = u64::from(LARGEST_SIDE) * u64::from(LARGEST_SIDE) * 4;
    assert!(wanted > MAX_HOST_BYTES);
    let refused = run(&mut gpu, &scanout_request([0, 0, 64, 64], 0, 1));
    assert_eq!(answer_type(&refused), OUT_OF_MEMORY);
    assert_eq!((gpu.host_bytes(), gpu.scanout_mode(), gpu.stats().errors), (0, None, 1));
}

#[test]
fn frees_the_host_copy_when_its_resource_leaves_the_scanout() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    create(&mut gpu, 2, DIRECT_FORMAT, 4, 2);
    run(&mut gpu, &attach_request(2, &[(8192, 32)]));
    assert_eq!(gpu.host_bytes(), 32);
    run(&mut gpu, &scanout_request([0, 0, 4, 2], 0, 2));
    assert_eq!((gpu.host_bytes(), gpu.host_view(1)), (32, None));
    assert_eq!(host_image(&gpu, 2), memory_bytes(8192, 32));
    run(&mut gpu, &scanout_request([0, 0, 0, 0], 0, 0));
    assert_eq!((gpu.host_bytes(), gpu.host_view(2)), (0, None));
    let stale = run(&mut gpu, &transfer_request([0, 0, 4, 2], 0, 2));
    assert_eq!((stale.effects, gpu.host_view(2)), (Vec::new(), None));
    run(&mut gpu, &scanout_request([0, 0, 4, 2], 0, 1));
    assert_eq!(host_image(&gpu, 1), memory_bytes(4096, 32));
    assert_eq!(gpu.host_bytes(), 32);
}

#[test]
fn keeps_the_host_copy_while_the_same_resource_moves_its_rectangle() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    let before = gpu.host_view(1).unwrap().as_ptr();
    run(&mut gpu, &scanout_request([1, 0, 2, 2], 0, 1));
    assert_eq!(gpu.host_view(1).unwrap().as_ptr(), before);
    assert_eq!(gpu.host_bytes(), 32);
}

#[test]
fn frees_the_host_copy_when_a_backend_resource_takes_the_display() {
    let mut gpu = gpu(true);
    ready_scanout(&mut gpu, 4, 2);
    command(&mut gpu, &scanout_request([0, 0, 640, 480], 0, 9), &ENVIRONMENT);
    gpu.supply_backend_resource(BackendAnswer::Found { width: 640.0, height: 480.0 });
    resume(&mut gpu, &ENVIRONMENT);
    assert_eq!((gpu.host_bytes(), gpu.host_view(1)), (0, None));
}

#[test]
fn leaves_the_resource_in_place_until_the_forget_effect_is_applied() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    let gone = run(&mut gpu, &request(command_type::RESOURCE_UNREF, &[1, 0]));
    assert_eq!(gone.effects.first(), Some(&Effect::ClearDisplay));
    assert_eq!(gpu.resource_count(), 1);
    gpu.forget(1);
    assert_eq!(gpu.resource_count(), 0);
    let plain = {
        create(&mut gpu, 2, DIRECT_FORMAT, 4, 4);
        run(&mut gpu, &request(command_type::RESOURCE_UNREF, &[2, 0]))
    };
    assert_eq!(plain.effects, vec![Effect::Forget(2)]);
}

#[test]
fn a_reset_drops_every_host_copy_and_every_counted_entry() {
    let mut gpu = gpu(false);
    ready_scanout(&mut gpu, 4, 2);
    gpu.reset();
    assert_eq!((gpu.host_bytes(), gpu.backing_entries(), gpu.resource_count()), (0, 0, 0));
}
