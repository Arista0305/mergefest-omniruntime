;; Has two memories of 1 page (64 KiB) each and grows the first by 2 pages, so it holds
;; 4 pages (256 KiB) in all, then finishes normally.
(module
  (memory 1)
  (memory 1)
  (func (export "run")
    (drop (memory.grow 0 (i32.const 2)))))
