(component
  (core module $report
    ;; One call per instance. 48 pages cover the bounded input, records and output.
    (memory (export "memory") 48)
    (global $end (mut i32) (i32.const 64))
    ;; Bytes 0..12 hold result<string, string> (tag, pointer, byte count).
    (data (i32.const 16) "headline")
    (data (i32.const 32) "Invalid headline")
    (data (i32.const 48) "\n—")
    (data (i32.const 52) " · ")
    (data (i32.const 56) " []")

    ;; Canonical lowering only requests new input buffers, aligned to 1 or 4.
    (func (export "realloc") (param i32 i32 i32) (param $size i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (i32.and (i32.add (global.get $end) (i32.const 3)) (i32.const -4)))
      (global.set $end (i32.add (local.get $ptr) (local.get $size)))
      (local.get $ptr))

    (func $append (param $ptr i32) (param $len i32)
      (memory.copy (global.get $end) (local.get $ptr) (local.get $len))
      (global.set $end (i32.add (global.get $end) (local.get $len))))

    (func $string (param $slot i32)
      (call $append (i32.load (local.get $slot)) (i32.load offset=4 (local.get $slot))))

    (func (export "run") (param $issue i32) (param $count i32)
          (param $config i32) (param $settings i32) (result i32)
      (local $start i32) (local $rows i32)
      ;; Expect a single pair with key "headline" and a non-empty value.
      (if (i32.or
            (i32.or (i32.ne (local.get $settings) (i32.const 1))
                    (i32.ne (i32.load offset=4 (local.get $config)) (i32.const 8)))
            (i32.or (i64.ne (i64.load (i32.load (local.get $config))) (i64.load (i32.const 16)))
                    (i32.eqz (i32.load offset=12 (local.get $config)))))
        (then
          (i32.store (i32.const 0) (i32.const 1))
          (i32.store (i32.const 4) (i32.const 32))
          (i32.store (i32.const 8) (i32.const 16))
          (return (i32.const 0))))

      (local.set $start (global.get $end))
      (call $string (i32.add (local.get $config) (i32.const 8)))
      (local.set $rows (global.get $end))
      (block $done
        (loop $next
          (br_if $done (i32.eqz (local.get $count)))
          ;; issue is 44 bytes. Skip done (status 3) and any due-date.
          (if (i32.and (i32.ne (i32.load8_u offset=16 (local.get $issue)) (i32.const 3))
                       (i32.eqz (i32.load8_u offset=32 (local.get $issue))))
            (then
              (call $append (i32.const 48) (i32.const 1))
              (call $string (local.get $issue))
              (call $append (i32.const 52) (i32.const 4))
              (call $string (i32.add (local.get $issue) (i32.const 8)))
              (if (i32.load8_u offset=20 (local.get $issue))
                (then
                  (call $append (i32.const 56) (i32.const 2))
                  (call $string (i32.add (local.get $issue) (i32.const 24)))
                  (call $append (i32.const 58) (i32.const 1))))))
          (local.set $issue (i32.add (local.get $issue) (i32.const 44)))
          (local.set $count (i32.sub (local.get $count) (i32.const 1)))
          (br $next)))
      (if (i32.eq (local.get $rows) (global.get $end))
        (then (call $append (i32.const 48) (i32.const 4))))
      (i32.store (i32.const 4) (local.get $start))
      (i32.store (i32.const 8) (i32.sub (global.get $end) (local.get $start)))
      (i32.const 0)))

  (core instance $i (instantiate $report))
  (type $status (enum "backlog" "todo" "in-progress" "done"))
  (type $issue (record
    (field "key" string) (field "title" string) (field "status" $status)
    (field "start-date" (option string)) (field "due-date" (option string))))
  (func $run (param "issues" (list $issue)) (param "config" (list (tuple string string)))
        (result (result string (error string)))
    (canon lift (core func $i "run")
      (memory (core memory $i "memory")) (realloc (core func $i "realloc"))))
  (instance $api
    (export "status" (type $status))
    (export "issue" (type $issue))
    (export "run" (func $run)))
  (export "nerveboard:mods/report@0.1.0" (instance $api)))
