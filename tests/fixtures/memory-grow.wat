;; Starts with 1 page (64 KiB) and grows by 15 more, so it holds exactly 1 MiB, then
;; finishes normally.
(module
  (memory (export "memory") 1)
  (func (export "run")
    (drop (memory.grow (i32.const 15)))))
