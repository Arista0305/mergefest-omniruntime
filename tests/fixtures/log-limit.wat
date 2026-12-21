;; One byte over the 1 MiB log budget.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (memory (export "memory") 17)
  (func (export "run")
    (call $log (i32.const 0) (i32.const 1048577))))
