;; Asks omnirt for the data point "person.full_name" and logs it, or logs "no name" if the
;; run has no person. The same thing examples/mess-menu does, written by hand.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "data_point_get" (func $get (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "person.full_name")
  (data (i32.const 32) "no name")
  (func (export "run")
    (local $len i32)
    ;; The name goes into a 256-byte buffer at 64.
    (local.set $len (call $get (i32.const 0) (i32.const 16) (i32.const 64) (i32.const 256)))
    (if (i32.lt_s (local.get $len) (i32.const 0))
      (then
        (call $log (i32.const 32) (i32.const 7))
        (return)))
    (call $log (i32.const 64) (local.get $len))))
