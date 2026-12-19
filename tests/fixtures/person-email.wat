;; Asks omnirt for the data point "person.email", which omnirt doesn't support yet.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "data_point_get" (func $get (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "person.email")
  (data (i32.const 32) "got an answer")
  (func (export "run")
    (drop (call $get (i32.const 0) (i32.const 12) (i32.const 64) (i32.const 256)))
    (call $log (i32.const 32) (i32.const 13))))
