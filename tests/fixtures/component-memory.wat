;; Each module needs 9 pages. Together they exceed a 16-page (1 MiB) store budget.
(component
  (core module $first (memory 9))
  (core module $second (memory 9) (func (export "run")))
  (core instance $a (instantiate $first))
  (core instance $b (instantiate $second))
  (func (export "run") (canon lift (core func $b "run"))))
