//! Serving requests that arrive as lines: the one loop behind every mode in which a krusty
//! process runs more than one request.
//!
//! Each line is a request and each request is answered with one line. What a line means and what
//! answers it belongs to the protocol that uses the loop (`command_server` for a build tool's
//! command lines, `worker` for Bazel's work requests); how requests run is decided here, once.
//! A request becomes a job, handed to `submit`, and the job writes its answer when it has
//! finished. Given the process's pool (`krusty::worker_pool::Pool::run_submitted`), requests
//! run on its threads, as many at once as the pool has, and are answered in the order they
//! finish.

use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex, PoisonError};

use krusty::worker_pool::Job;

/// The work of one request: run it and return the line that answers it.
pub type Answer = Box<dyn FnOnce() -> String + Send>;

/// Serve the requests `input` holds until it ends. `accept` reads a line as a request; an error
/// from it ends the serving with that error, after the requests before it. Blank lines are
/// skipped, and a line `accept` has no answer for is answered by nothing. Each answer is written to `output` as one line and flushed.
pub fn serve<W: Write + Send + 'static>(
    input: &mut dyn BufRead,
    output: &Arc<Mutex<W>>,
    accept: &dyn Fn(&str) -> Result<Option<Answer>, String>,
    submit: &dyn Fn(Job),
) -> Result<(), String> {
    for line in input.lines() {
        let line = line.map_err(|error| format!("cannot read a request: {error}"))?;
        if line.trim().is_empty() {
            continue;
        }
        // A line may be one that takes no answer of its own.
        let Some(answer) = accept(&line)? else {
            continue;
        };
        let output = Arc::clone(output);
        submit(Box::new(move || {
            let answer = answer();
            let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
            // Whoever asked has gone away if this fails, and there is nobody to tell.
            let _ = writeln!(output, "{answer}").and_then(|()| output.flush());
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upper(line: &str) -> Result<Option<Answer>, String> {
        if line == "stop" {
            return Err("asked to stop".to_owned());
        }
        if line == "quiet" {
            return Ok(None);
        }
        let line = line.to_owned();
        Ok(Some(Box::new(move || line.to_uppercase())))
    }

    #[test]
    fn every_request_is_answered_when_its_job_runs_in_whatever_order() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let jobs = Mutex::new(Vec::new());
        let served = serve(
            &mut "a\n\n  \nb\nquiet\nc\n".as_bytes(),
            &output,
            &upper,
            &|job| jobs.lock().unwrap().push(job),
        );
        assert_eq!(served, Ok(()));
        assert_eq!(*output.lock().unwrap(), b"");
        for job in jobs.into_inner().unwrap().into_iter().rev() {
            job();
        }
        assert_eq!(*output.lock().unwrap(), b"C\nB\nA\n");
    }

    #[test]
    fn a_line_that_is_refused_ends_the_serving_after_the_requests_before_it() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let served = serve(&mut "a\nstop\nb\n".as_bytes(), &output, &upper, &|job| {
            job()
        });
        assert_eq!(served, Err("asked to stop".to_owned()));
        assert_eq!(*output.lock().unwrap(), b"A\n");
    }
}
