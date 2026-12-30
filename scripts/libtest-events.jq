# Read a libtest run recorded with `--format json` (jq -R -n, one raw line per input).
#
#   $mode "log":    the run as libtest's default output prints it.
#   $mode "events": the event stream, completed when the run was cut off: every test that had started
#                   and not finished has failed with $ended as its output, so a converter that needs
#                   the closing suite event still reads it.
#
# A line that is not an event is output that bypassed the capture. The log keeps it.

def seconds: if .exec_time then " <\(.exec_time * 1000 | round / 1000)s>" else "" end;

[inputs | . as $line | ((try fromjson catch null) | if type == "object" and has("type") then . else null end)
  | {line: $line, event: .}] as $lines
| [$lines[].event | select(. != null)] as $events
| [$events[] | select(.type == "test")] as $tests
| (([$events[] | select(.type == "suite" and .event == "started")] | length)
   == ([$events[] | select(.type == "suite" and .event != "started")] | length)) as $complete
| (if $complete then []
   else (reduce ($tests[] | select(.event == "ok" or .event == "failed" or .event == "ignored")) as $test
           ({}; .[$test.name] = true)) as $finished
     | [$tests[] | select(.event == "started" and ($finished[.name] | not)) | .name]
   end) as $unfinished
| if $mode == "events" then
    ($events[] | tojson),
    (if $complete or ($events | length) == 0 then empty else
      ($unfinished[] | {type: "test", name: ., event: "failed", stdout: "\($ended)\n"} | tojson),
      ({type: "suite", event: "failed",
        passed: ([$tests[] | select(.event == "ok")] | length),
        failed: (([$tests[] | select(.event == "failed")] | length) + ($unfinished | length)),
        ignored: ([$tests[] | select(.event == "ignored")] | length),
        measured: 0, filtered_out: 0, exec_time: 0} | tojson)
    end)
  else
    ($lines[] | if .event == null then .line
      elif .event.type == "suite" and .event.event == "started" then "", "running \(.event.test_count) tests"
      elif .event.type == "test" and .event.event == "ok" then "test \(.event.name) ... ok\(.event | seconds)"
      elif .event.type == "test" and .event.event == "ignored" then "test \(.event.name) ... ignored"
      elif .event.type == "test" and .event.event == "failed" then "test \(.event.name) ... FAILED\(.event | seconds)"
      elif .event.type == "test" and .event.event == "timeout" then
        "test \(.event.name) has been running for over 60 seconds"
      else empty end),
    ([$tests[] | select(.event == "failed")] as $failed
     | if ($failed | length) == 0 then empty else
         "", "failures:", "",
         ($failed[] | "---- \(.name) stdout ----", (.stdout // "" | rtrimstr("\n")), ""),
         "failures:", ($failed | sort_by(.name)[] | "    \(.name)")
       end),
    ($events[] | select(.type == "suite" and .event != "started")
     | "", "test result: \(if .event == "ok" then "ok" else "FAILED" end). \(.passed) passed; \(.failed) failed; \(.ignored) ignored; \(.measured) measured; \(.filtered_out) filtered out; finished in \(.exec_time * 100 | round / 100)s"),
    ($unfinished[] | "test \(.) was still running")
  end
