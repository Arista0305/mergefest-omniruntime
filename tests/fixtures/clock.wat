;; Logs the time omnirt gives it, in seconds since 1970, as a decimal number.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "clock_now" (func $now (result i32)))
  (memory (export "memory") 1)
  (func (export "run")
    (local $rest i32)
    (local $at i32)
    ;; The digits are written backwards, ending at 16.
    (local.set $at (i32.const 16))
    (local.set $rest (call $now))
    (loop $digit
      (local.set $at (i32.sub (local.get $at) (i32.const 1)))
      (i32.store8 (local.get $at)
        (i32.add (i32.const 48) (i32.rem_u (local.get $rest) (i32.const 10))))
      (local.set $rest (i32.div_u (local.get $rest) (i32.const 10)))
      (br_if $digit (local.get $rest)))
    (call $log (local.get $at) (i32.sub (i32.const 16) (local.get $at)))))
