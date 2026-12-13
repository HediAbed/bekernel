use std::collections::BTreeSet;

use wasmparser::{ExternalKind, Parser, Payload};

use crate::XtaskError;

const FIRST_OFFSET: u64 = 0;

pub const FILE_NAME: &str = "loader.wasm";

pub const TEXT: &str = r#"(module
  (type $deliver (func (param i32 i32 i32 i32) (result i32)))
  (type $call1 (func (param i32) (result i32)))
  (type $call4 (func (param i32 i32 i32 i32) (result i32)))
  (type $call0 (func (result i32)))
  (type $switch (func (param i64 i64 i32 i32) (result i32)))
  (import "Reflect" "get" (func $get (param externref externref) (result externref)))
  (import "Reflect" "set" (func $set (param externref externref externref) (result i32)))
  (import "Reflect" "has" (func $has (param externref externref) (result i32)))
  (import "Reflect" "apply" (func $apply (param externref externref externref) (result externref)))
  (import "Reflect" "construct" (func $construct (param externref externref) (result externref)))
  (import "Array" "of" (func $of0 (result externref)))
  (import "Array" "of" (func $of1 (param externref) (result externref)))
  (import "Array" "of" (func $of2 (param externref externref) (result externref)))
  (import "Array" "of" (func $of3 (param externref externref externref) (result externref)))
  (import "Array" "of" (func $of4 (param externref externref externref externref) (result externref)))
  (import "Array" "of" (func $of5 (param externref externref externref externref externref) (result externref)))
  (import "Array" "of" (func $of6 (param externref externref externref externref externref externref) (result externref)))
  (import "globalThis" "Number" (func $box_i32 (param i32) (result externref)))
  (import "globalThis" "Number" (func $box_f64 (param f64) (result externref)))
  (import "globalThis" "Number" (func $unbox_f64 (param externref) (result f64)))
  (import "globalThis" "Boolean" (func $truthy (param externref) (result i32)))
  (import "globalThis" "BigInt" (func $box_i64 (param i64) (result externref)))
  (import "Object" "is" (func $is (param externref externref) (result i32)))
  (import "Atomics" "load" (func $atomics_load (param externref i32) (result i32)))
  (import "Atomics" "store" (func $atomics_store (param externref i32 i32)))
  (import "Atomics" "add" (func $atomics_add (param externref i32 i32)))
  (import "Atomics" "or" (func $atomics_or (param externref i32 i32)))
  (import "Atomics" "and" (func $atomics_and (param externref i32 i32)))
  (import "Atomics" "exchange" (func $atomics_exchange (param externref i32 i32) (result i32)))
  (import "Atomics" "compareExchange" (func $atomics_compare_exchange (param externref i32 i32 i32) (result i32)))
  (import "Atomics" "notify" (func $atomics_notify (param externref i32)))
  (import "Atomics" "wait" (func $atomics_wait (param externref i32 i32 f64)))
  (import "Atomics" "waitAsync" (func $wait_async (param externref i32 i32 f64) (result externref)))
  (import "globalThis" "setTimeout" (func $set_timeout (param externref f64) (result f64)))
  (import "globalThis" "clearTimeout" (func $clear_timeout (param f64)))
  (import "globalThis" "queueMicrotask" (func $queue_microtask (param externref)))
  (import "globalThis" "Promise" (global $promise externref))
  (import "'" "then" (global $then_name externref))
  (import "'" "promise" (global $promise_name externref))
  (import "globalThis" "Error" (global $error_class externref))
  (import "globalThis" "BigInt" (func $unbox_i64 (param externref) (result i64)))
  (import "'" "at" (global $at_name externref))
  (import "'" "read" (global $read_name externref))
  (import "'" "write" (global $write_name externref))
  (import "globalThis" "Object" (global $object_class externref))
  (import "'" "async" (global $async_name externref))
  (import "'" "value" (global $value_name externref))
  (import "'" "not-equal" (global $not_equal_name externref))
  (import "WebAssembly" "JSTag" (tag $js (param externref)))
  (import "globalThis" "globalThis" (global $global externref))
  (import "globalThis" "Function" (global $function externref))
  (import "globalThis" "TextDecoder" (global $text_decoder externref))
  (import "globalThis" "Uint8Array" (global $uint8_array externref))
  (import "globalThis" "Int32Array" (global $int32_array externref))
  (import "globalThis" "Uint16Array" (global $uint16_array externref))
  (import "'" "buffer" (global $buffer_name externref))
  (import "'" "decode" (global $decode_name externref))
  (import "'" "prototype" (global $prototype_name externref))
  (import "'" "set" (global $set_name externref))
  (import "'" "bind" (global $bind_name externref))
  (import "'" "memory" (global $memory_name externref))
  (import "'" "js_event" (global $event_name externref))
  (table $handles (export "handles") 1024 externref)
  (table $functions (export "functions") 8192 funcref)
  (type $link (struct (field i32)))
  (table $words 1024 externref)
  (table $halves 1024 externref)
  (global $free_head (mut i32) (i32.const 0))
  (global $free_count (mut i32) (i32.const 0))
  (global $next (mut i32) (i32.const 8))
  (global $handler (mut i32) (i32.const 0))
  (global $poll_index (mut i32) (i32.const 0))
  (global $exit_index (mut i32) (i32.const 0))
  (global $switch_index (mut i32) (i32.const 0))
  (global $yield_index (mut i32) (i32.const 0))
  (global $unsupported_index (mut i32) (i32.const 0))
  (global $decoder (mut externref) (ref.null extern))
  (global $decode (mut externref) (ref.null extern))
  (global $bind (mut externref) (ref.null extern))
  (global $set_bytes (mut externref) (ref.null extern))
  (global $then (mut externref) (ref.null extern))
  (global $at_options (mut externref) (ref.null extern))
  (global $event (mut externref) (ref.null extern))
  (func $small (param $value i32) (result externref)
    (if (result externref)
      (i32.eq (i32.shr_s (i32.shl (local.get $value) (i32.const 1)) (i32.const 1)) (local.get $value))
      (then (extern.convert_any (ref.i31 (local.get $value))))
      (else (call $box_i32 (local.get $value)))))
  (func $number (param $value f64) (result externref)
    (if (result externref)
      (i32.and
        (f64.eq (f64.trunc (local.get $value)) (local.get $value))
        (f64.lt (f64.abs (local.get $value)) (f64.const 1073741824)))
      (then (call $small (i32.trunc_f64_s (local.get $value))))
      (else (call $box_f64 (local.get $value)))))
  (func $value (param $handle i32) (result externref)
    (table.get $handles (local.get $handle)))
  (func $alloc (param $object externref) (result i32)
    (local $handle i32)
    (if (ref.is_null (local.get $object))
      (then (local.set $object (table.get $handles (i32.const 1)))))
    (if (global.get $free_count)
      (then
        (local.set $handle (global.get $free_head))
        (global.set $free_head
          (struct.get $link 0 (ref.cast (ref $link) (any.convert_extern (table.get $handles (local.get $handle))))))
        (global.set $free_count (i32.sub (global.get $free_count) (i32.const 1))))
      (else
        (local.set $handle (global.get $next))
        (global.set $next (i32.add (local.get $handle) (i32.const 1)))
        (if (i32.ge_u (local.get $handle) (table.size $handles))
          (then (drop (table.grow $handles (ref.null extern) (table.size $handles)))))))
    (table.set $handles (local.get $handle) (local.get $object))
    (local.get $handle))
  (func $fail (param $error externref) (result i32)
    (i32.sub (i32.const 0) (call $alloc (local.get $error))))
  (func $is_free (param $slot externref) (result i32)
    (i32.or
      (ref.is_null (local.get $slot))
      (ref.test (ref $link) (any.convert_extern (local.get $slot)))))
  (func $release (export "js_release") (param $handle i32)
    (if (call $is_free (table.get $handles (local.get $handle))) (then (return)))
    (table.set $handles (local.get $handle)
      (extern.convert_any (struct.new $link (global.get $free_head))))
    (if (i32.lt_u (local.get $handle) (table.size $words))
      (then (table.set $words (local.get $handle) (ref.null extern))))
    (if (i32.lt_u (local.get $handle) (table.size $halves))
      (then (table.set $halves (local.get $handle) (ref.null extern))))
    (global.set $free_head (local.get $handle))
    (global.set $free_count (i32.add (global.get $free_count) (i32.const 1))))
  (func (export "js_live") (result i32)
    (i32.sub (i32.sub (global.get $next) (i32.const 8)) (global.get $free_count)))
  (func $view_over (param $constructor externref) (param $handle i32) (result externref)
    (local $object externref)
    (local $buffer externref)
    (local.set $object (table.get $handles (local.get $handle)))
    (local.set $buffer (call $get (local.get $object) (global.get $buffer_name)))
    (if (call $is (local.get $buffer) (table.get $handles (i32.const 1)))
      (then (local.set $buffer (local.get $object))))
    (call $construct (local.get $constructor) (call $of1 (local.get $buffer))))
  (func $words_of (param $handle i32) (result externref)
    (local $view externref)
    (if (i32.ge_u (local.get $handle) (table.size $words))
      (then (drop (table.grow $words (ref.null extern) (table.size $words)))))
    (local.set $view (table.get $words (local.get $handle)))
    (if (ref.is_null (local.get $view))
      (then
        (local.set $view (call $view_over (global.get $int32_array) (local.get $handle)))
        (table.set $words (local.get $handle) (local.get $view))))
    (local.get $view))
  (func $halves_of (param $handle i32) (result externref)
    (local $view externref)
    (if (i32.ge_u (local.get $handle) (table.size $halves))
      (then (drop (table.grow $halves (ref.null extern) (table.size $halves)))))
    (local.set $view (table.get $halves (local.get $handle)))
    (if (ref.is_null (local.get $view))
      (then
        (local.set $view (call $view_over (global.get $uint16_array) (local.get $handle)))
        (table.set $halves (local.get $handle) (local.get $view))))
    (local.get $view))
  (func (export "js_dup") (param $handle i32) (result i32)
    (call $alloc (call $value (local.get $handle))))
  (func (export "js_attach") (param $host externref) (param $loader externref) (param $base externref) (param $attachment externref)
    (table.set $handles (i32.const 3) (local.get $host))
    (table.set $handles (i32.const 5) (local.get $base))
    (table.set $handles (i32.const 6) (local.get $attachment))
    (table.set $handles (i32.const 7) (local.get $loader))
    (table.set $handles (i32.const 4) (call $get (local.get $host) (global.get $memory_name)))
    (global.set $event (call $get (local.get $loader) (global.get $event_name))))
  (func (export "js_set_suspenders") (param $poll i32) (param $exit i32) (param $switch i32) (param $yield i32)
    (global.set $poll_index (local.get $poll))
    (global.set $exit_index (local.get $exit))
    (global.set $switch_index (local.get $switch))
    (global.set $yield_index (local.get $yield)))
  (func (export "js_set_unsupported") (param $index i32)
    (global.set $unsupported_index (local.get $index)))
  (func $settled (param $result i32) (result externref)
    (if (result externref) (i32.lt_s (local.get $result) (i32.const 0))
      (then (call $get (table.get $handles (i32.sub (i32.const 0) (local.get $result))) (global.get $promise_name)))
      (else (call $small (local.get $result)))))
  (func (export "js_suspend_poll_oneoff") (param i32 i32 i32 i32) (result externref)
    (call $settled
      (call_indirect $functions (type $call4)
        (local.get 0) (local.get 1) (local.get 2) (local.get 3) (global.get $poll_index))))
  (func (export "js_suspend_proc_exit") (param i32) (result externref)
    (call $settled (call_indirect $functions (type $call1) (local.get 0) (global.get $exit_index))))
  (func (export "js_suspend_wasm_switch_to") (param i64 i64 i32 i32) (result externref)
    (call $settled
      (call_indirect $functions (type $switch)
        (local.get 0) (local.get 1) (local.get 2) (local.get 3) (global.get $switch_index))))
  (func (export "js_suspend_sched_yield") (result externref)
    (call $settled (call_indirect $functions (type $call0) (global.get $yield_index))))
  (func (export "js_unsupported") (param $call externref) (param $message externref)
    (drop (call_indirect $functions (type $call1) (call $alloc (local.get $call)) (global.get $unsupported_index)))
    (throw $js (call $construct (global.get $error_class) (call $of1 (local.get $message)))))
  (func (export "js_i64") (param $handle i32) (result i64)
    (call $unbox_i64 (call $value (local.get $handle))))
  (func (export "js_set_handler") (param $index i32)
    (global.set $handler (local.get $index)))
  (func (export "js_event") (param $tag i32) (param $failed i32) (param $extra i32) (param $object externref) (result externref)
    (local $handle i32)
    (local $answer i32)
    (local $result externref)
    (local.set $handle (call $alloc (local.get $object)))
    (local.set $answer
      (call_indirect $functions (type $deliver)
        (local.get $tag) (local.get $failed) (local.get $extra) (local.get $handle) (global.get $handler)))
    (if (local.get $answer)
      (then
        (local.set $result (table.get $handles (local.get $answer)))
        (call $release (local.get $answer)))
      (else (local.set $result (table.get $handles (i32.const 1)))))
    (call $release (local.get $handle))
    (local.get $result))
  (func $make_callback (param $tag i32) (param $failed i32) (param $extra i32) (result externref)
    (call $apply (global.get $bind) (global.get $event)
      (call $of4
        (table.get $handles (i32.const 1))
        (call $small (local.get $tag))
        (call $small (local.get $failed))
        (call $small (local.get $extra)))))
  (func (export "js_callback") (param $tag i32) (param $failed i32) (param $extra i32) (result i32)
    (call $alloc (call $make_callback (local.get $tag) (local.get $failed) (local.get $extra))))
  (func (export "js_set_timeout") (param $tag i32) (param $extra i32) (param $milliseconds f64) (result f64)
    (call $set_timeout (call $make_callback (local.get $tag) (i32.const 0) (local.get $extra)) (local.get $milliseconds)))
  (func (export "js_clear_timeout") (param $timer f64)
    (call $clear_timeout (local.get $timer)))
  (func (export "js_wait_async") (param $buffer i32) (param $word i32) (param $expected i32) (param $timeout f64) (param $tag i32) (param $extra i32)
    (local $result externref)
    (local $value externref)
    (local $callback externref)
    (local.set $result (call $wait_async (call $words_of (local.get $buffer)) (local.get $word) (local.get $expected) (local.get $timeout)))
    (local.set $callback (call $make_callback (local.get $tag) (i32.const 0) (local.get $extra)))
    (local.set $value (call $get (local.get $result) (global.get $value_name)))
    (if (call $truthy (call $get (local.get $result) (global.get $async_name)))
      (then (drop (call $apply (global.get $then) (local.get $value) (call $of1 (local.get $callback)))))
      (else
        (if (call $is (local.get $value) (global.get $not_equal_name))
          (then (call $queue_microtask (local.get $callback)))))))
  (func (export "js_string") (param $pointer i32) (param $length i32) (result i32)
    (local $view externref)
    (local.set $view
      (call $construct (global.get $uint8_array)
        (call $of3
          (call $get (table.get $handles (i32.const 4)) (global.get $buffer_name))
          (call $small (local.get $pointer))
          (call $small (local.get $length)))))
    (call $alloc (call $apply (global.get $decode) (global.get $decoder) (call $of1 (local.get $view)))))
  (func (export "js_number") (param $value f64) (result i32)
    (call $alloc (call $number (local.get $value))))
  (func (export "js_bigint") (param $value i64) (result i32)
    (call $alloc (call $box_i64 (local.get $value))))
  (func (export "js_f64") (param $handle i32) (result f64)
    (call $unbox_f64 (call $value (local.get $handle))))
  (func (export "js_truthy") (param $handle i32) (result i32)
    (call $truthy (call $value (local.get $handle))))
  (func (export "js_same") (param $first i32) (param $second i32) (result i32)
    (call $is (call $value (local.get $first)) (call $value (local.get $second))))
  (func (export "js_is_undefined") (param $handle i32) (result i32)
    (call $is (call $value (local.get $handle)) (table.get $handles (i32.const 1))))
  (func (export "js_get") (param $object i32) (param $key i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (return (call $alloc (call $get (call $value (local.get $object)) (call $value (local.get $key))))))
      (unreachable))
    (call $fail))
  (func (export "js_set") (param $object i32) (param $key i32) (param $value i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (return (call $set (call $value (local.get $object)) (call $value (local.get $key)) (call $value (local.get $value)))))
      (unreachable))
    (call $fail))
  (func (export "js_has") (param $object i32) (param $key i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (return (call $has (call $value (local.get $object)) (call $value (local.get $key)))))
      (unreachable))
    (call $fail))
  (func (export "js_apply") (param $function i32) (param $this i32) (param $arguments i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (return (call $alloc (call $apply (call $value (local.get $function)) (call $value (local.get $this)) (call $value (local.get $arguments))))))
      (unreachable))
    (call $fail))
  (func (export "js_construct") (param $constructor i32) (param $arguments i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (return (call $alloc (call $construct (call $value (local.get $constructor)) (call $value (local.get $arguments))))))
      (unreachable))
    (call $fail))
  (func (export "js_array0") (result i32)
    (call $alloc (call $of0)))
  (func (export "js_array1") (param i32) (result i32)
    (call $alloc (call $of1 (call $value (local.get 0)))))
  (func (export "js_array2") (param i32 i32) (result i32)
    (call $alloc (call $of2 (call $value (local.get 0)) (call $value (local.get 1)))))
  (func (export "js_array3") (param i32 i32 i32) (result i32)
    (call $alloc (call $of3 (call $value (local.get 0)) (call $value (local.get 1)) (call $value (local.get 2)))))
  (func (export "js_array4") (param i32 i32 i32 i32) (result i32)
    (call $alloc (call $of4 (call $value (local.get 0)) (call $value (local.get 1)) (call $value (local.get 2)) (call $value (local.get 3)))))
  (func (export "js_array5") (param i32 i32 i32 i32 i32) (result i32)
    (call $alloc (call $of5 (call $value (local.get 0)) (call $value (local.get 1)) (call $value (local.get 2)) (call $value (local.get 3)) (call $value (local.get 4)))))
  (func (export "js_array6") (param i32 i32 i32 i32 i32 i32) (result i32)
    (call $alloc (call $of6 (call $value (local.get 0)) (call $value (local.get 1)) (call $value (local.get 2)) (call $value (local.get 3)) (call $value (local.get 4)) (call $value (local.get 5)))))
  (func (export "js_half_load") (param $buffer i32) (param $index i32) (result i32)
    (call $atomics_load (call $halves_of (local.get $buffer)) (local.get $index)))
  (func (export "js_half_store") (param $buffer i32) (param $index i32) (param $value i32)
    (call $atomics_store (call $halves_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_load") (param $buffer i32) (param $index i32) (result i32)
    (call $atomics_load (call $words_of (local.get $buffer)) (local.get $index)))
  (func (export "js_atomic_store") (param $buffer i32) (param $index i32) (param $value i32)
    (call $atomics_store (call $words_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_add") (param $buffer i32) (param $index i32) (param $value i32)
    (call $atomics_add (call $words_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_or") (param $buffer i32) (param $index i32) (param $value i32)
    (call $atomics_or (call $words_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_and") (param $buffer i32) (param $index i32) (param $value i32)
    (call $atomics_and (call $words_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_exchange") (param $buffer i32) (param $index i32) (param $value i32) (result i32)
    (call $atomics_exchange (call $words_of (local.get $buffer)) (local.get $index) (local.get $value)))
  (func (export "js_atomic_compare_exchange") (param $buffer i32) (param $index i32) (param $expected i32) (param $replacement i32) (result i32)
    (call $atomics_compare_exchange (call $words_of (local.get $buffer)) (local.get $index) (local.get $expected) (local.get $replacement)))
  (func (export "js_atomic_notify") (param $buffer i32) (param $index i32)
    (call $atomics_notify (call $words_of (local.get $buffer)) (local.get $index)))
  (func (export "js_atomic_wait") (param $buffer i32) (param $index i32) (param $expected i32) (param $timeout f64)
    (call $atomics_wait (call $words_of (local.get $buffer)) (local.get $index) (local.get $expected) (local.get $timeout)))
  (func $bytes_over (param $handle i32) (param $offset i32) (param $length i32) (result externref)
    (local $object externref)
    (local $buffer externref)
    (local.set $object (table.get $handles (local.get $handle)))
    (local.set $buffer (call $get (local.get $object) (global.get $buffer_name)))
    (if (call $is (local.get $buffer) (table.get $handles (i32.const 1)))
      (then (local.set $buffer (local.get $object))))
    (call $construct (global.get $uint8_array)
      (call $of3 (local.get $buffer)
        (call $number (f64.convert_i32_u (local.get $offset)))
        (call $number (f64.convert_i32_u (local.get $length))))))
  (func (export "js_copy") (param $target i32) (param $target_offset i32) (param $source i32) (param $source_offset i32) (param $length i32) (result i32)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (drop
          (call $apply (global.get $set_bytes)
            (call $bytes_over (local.get $target) (local.get $target_offset) (local.get $length))
            (call $of1 (call $bytes_over (local.get $source) (local.get $source_offset) (local.get $length)))))
        (return (i32.const 0)))
      (unreachable))
    (call $fail))
  (func $transfer (param $method externref) (param $file i32) (param $buffer i32) (param $offset i32) (param $length i32) (param $at f64) (result f64)
    (local $target externref)
    (block $caught (result externref)
      (try_table (catch $js $caught)
        (local.set $target (table.get $handles (local.get $file)))
        (drop (call $set (global.get $at_options) (global.get $at_name) (call $number (local.get $at))))
        (return
          (call $unbox_f64
            (call $apply (call $get (local.get $target) (local.get $method)) (local.get $target)
              (call $of2 (call $bytes_over (local.get $buffer) (local.get $offset) (local.get $length)) (global.get $at_options))))))
      (unreachable))
    (f64.convert_i32_s (call $fail)))
  (func (export "js_file_read") (param $file i32) (param $buffer i32) (param $offset i32) (param $length i32) (param $at f64) (result f64)
    (call $transfer (global.get $read_name) (local.get $file) (local.get $buffer) (local.get $offset) (local.get $length) (local.get $at)))
  (func (export "js_file_write") (param $file i32) (param $buffer i32) (param $offset i32) (param $length i32) (param $at f64) (result f64)
    (call $transfer (global.get $write_name) (local.get $file) (local.get $buffer) (local.get $offset) (local.get $length) (local.get $at)))
  (func $start
    (global.set $at_options (call $construct (global.get $object_class) (call $of0)))
    (global.set $then
      (call $get (call $get (global.get $promise) (global.get $prototype_name)) (global.get $then_name)))
    (global.set $set_bytes
      (call $get (call $get (global.get $uint8_array) (global.get $prototype_name)) (global.get $set_name)))
    (table.set $handles (i32.const 1) (call $get (call $of0) (call $small (i32.const 0))))
    (table.set $handles (i32.const 2) (global.get $global))
    (global.set $decoder (call $construct (global.get $text_decoder) (call $of0)))
    (global.set $decode
      (call $get (call $get (global.get $text_decoder) (global.get $prototype_name)) (global.get $decode_name)))
    (global.set $bind
      (call $get (call $get (global.get $function) (global.get $prototype_name)) (global.get $bind_name))))
  (start $start)
)"#;

pub fn module() -> Result<Vec<u8>, XtaskError> {
    wat::parse_str(TEXT).map_err(|error| XtaskError::LoaderCore(error.to_string()))
}

fn failed(error: &wasmparser::BinaryReaderError) -> XtaskError {
    XtaskError::LoaderCore(error.to_string())
}

pub fn exported_functions(module: &[u8]) -> Result<BTreeSet<String>, XtaskError> {
    let mut names = BTreeSet::new();
    for payload in Parser::new(FIRST_OFFSET).parse_all(module) {
        if let Payload::ExportSection(exports) = payload.map_err(|error| failed(&error))? {
            for export in exports {
                let export = export.map_err(|error| failed(&error))?;
                if export.kind == ExternalKind::Func {
                    names.insert(export.name.to_owned());
                }
            }
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imported_modules(module: &[u8]) -> Result<BTreeSet<String>, XtaskError> {
        let mut modules = BTreeSet::new();
        for payload in Parser::new(FIRST_OFFSET).parse_all(module) {
            if let Payload::ImportSection(imports) = payload.map_err(|error| failed(&error))? {
                for import in imports.into_imports() {
                    modules.insert(import.map_err(|error| failed(&error))?.module.to_owned());
                }
            }
        }
        Ok(modules)
    }

    const PROVIDED_MODULES: [&str; 7] =
        ["Reflect", "Array", "globalThis", "Object", "Atomics", "WebAssembly", "'"];

    #[test]
    fn imports_only_what_the_global_object_and_the_string_constants_provide() {
        let modules = imported_modules(&module().unwrap()).unwrap();
        let foreign: Vec<&String> =
            modules.iter().filter(|module| !PROVIDED_MODULES.contains(&module.as_str())).collect();
        assert_eq!(foreign, Vec::<&String>::new());
    }

    #[test]
    fn exports_the_operations_the_modules_import_under_one_prefix() {
        let functions = exported_functions(&module().unwrap()).unwrap();
        assert!(functions.contains("js_get") && functions.contains("js_event"));
        assert!(functions.iter().all(|name| name.starts_with("js_")), "{functions:?}");
    }
}
