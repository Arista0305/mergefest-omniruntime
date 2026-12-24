;; Deletes the key used by counter.wat and logs whether it was there. Then sets the key,
;; deletes it again, and logs the time in seconds since 1970.
(component
  (import "omnirt:app/logging@0.1.0" (instance $logging
    (export "log" (func (param "message" string)))))
  (import "omnirt:app/storage@0.1.0" (instance $storage
    (type $e (enum "invalid-key" "quota-exceeded"))
    (export "storage-error" (type $error (eq $e)))
    (export "set" (func (param "key" (list u8)) (param "value" (list u8))
      (result (result (error $error)))))
    (export "delete" (func (param "key" (list u8)) (result (result bool (error $error)))))))
  (import "omnirt:app/clock@0.1.0" (instance $clock
    (export "now" (func (result u64)))))

  (core module $memory (memory (export "memory") 1))
  (core instance $m (instantiate $memory))
  (core func $log (canon lower (func $logging "log") (memory (core memory $m "memory"))))
  (core func $set (canon lower (func $storage "set") (memory (core memory $m "memory"))))
  (core func $delete (canon lower (func $storage "delete") (memory (core memory $m "memory"))))
  (core func $now (canon lower (func $clock "now")))

  (core module $app
    (import "host" "memory" (memory 1))
    (import "host" "log" (func $log (param i32 i32)))
    ;; The last parameter is where the result goes: 0 or 1 for ok or error, then the value.
    (import "host" "set" (func $set (param i32 i32 i32 i32 i32)))
    (import "host" "delete" (func $delete (param i32 i32 i32)))
    (import "host" "now" (func $now (result i64)))
    (data (i32.const 0) "count")
    (data (i32.const 16) "deleted")
    (data (i32.const 32) "missing")

    (func $delete_count
      (call $delete (i32.const 0) (i32.const 5) (i32.const 48))
      (if (i32.load8_u (i32.const 48)) (then unreachable))
      (if (i32.load8_u (i32.const 49))
        (then (call $log (i32.const 16) (i32.const 7)))
        (else (call $log (i32.const 32) (i32.const 7)))))

    (func $log_time
      (local $rest i64)
      (local $at i32)
      ;; The digits are written backwards, ending at 96.
      (local.set $at (i32.const 96))
      (local.set $rest (call $now))
      (loop $digit
        (local.set $at (i32.sub (local.get $at) (i32.const 1)))
        (i64.store8 (local.get $at)
          (i64.add (i64.const 48) (i64.rem_u (local.get $rest) (i64.const 10))))
        (local.set $rest (i64.div_u (local.get $rest) (i64.const 10)))
        (br_if $digit (i64.ne (local.get $rest) (i64.const 0))))
      (call $log (local.get $at) (i32.sub (i32.const 96) (local.get $at))))

    (func (export "run")
      (call $delete_count)
      (call $set (i32.const 0) (i32.const 5) (i32.const 0) (i32.const 1) (i32.const 48))
      (if (i32.load8_u (i32.const 48)) (then unreachable))
      (call $delete_count)
      (call $log_time)))

  (core instance $i (instantiate $app (with "host" (instance
    (export "memory" (memory $m "memory"))
    (export "log" (func $log))
    (export "set" (func $set))
    (export "delete" (func $delete))
    (export "now" (func $now))))))
  (func (export "run") (canon lift (core func $i "run"))))
