//! Python bindings for tick-tape. A world is any Python object with
//! `step(tick, inputs)`, `encode() -> bytes`, `snapshot()` and `restore(s)`.
use ::tick_tape as tt;
use honest_core::Sink;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};
use std::cell::RefCell;
use std::collections::BTreeMap;

fn err(e: tt::TapeError) -> PyErr {
    PyValueError::new_err(e.to_string())
}

/// Wall time to whole ticks, with an integer accumulator.
#[pyclass(module = "tick_tape")]
struct Pacer(tt::Pacer);

#[pymethods]
impl Pacer {
    #[new]
    #[pyo3(signature = (tick_us=1_000_000, rate_num=1, rate_den=1))]
    fn new(tick_us: u64, rate_num: u64, rate_den: u64) -> PyResult<Self> {
        tt::Pacer::new(tick_us, rate_num, rate_den)
            .map(Self)
            .map_err(err)
    }

    /// Account for frame_us of wall time; returns the whole ticks now owed.
    fn advance(&mut self, frame_us: u64) -> u64 {
        self.0.advance(frame_us)
    }

    /// (numerator, denominator) of the next tick elapsed: drawing only.
    fn alpha(&self) -> (u128, u128) {
        self.0.alpha()
    }

    /// Ticks owed minus ticks run.
    fn behind(&self, ran: u64) -> i128 {
        self.0.behind(ran)
    }
}

struct PyWorld {
    obj: Py<PyAny>,
    error: RefCell<Option<PyErr>>,
}

impl PyWorld {
    fn keep(&self, r: PyResult<()>) {
        if let Err(e) = r {
            self.error.borrow_mut().get_or_insert(e);
        }
    }
}

impl tt::World for PyWorld {
    type Input = Py<PyAny>;
    type Snapshot = Py<PyAny>;

    fn step(&mut self, tick: u64, inputs: &[Py<PyAny>]) {
        let r = Python::attach(|py| -> PyResult<()> {
            let list = PyList::new(py, inputs.iter().map(|i| i.clone_ref(py)))?;
            self.obj.call_method1(py, "step", (tick, list))?;
            Ok(())
        });
        self.keep(r);
    }

    fn encode<S: Sink>(&self, out: &mut S) {
        let r = Python::attach(|py| -> PyResult<()> {
            let b = self.obj.call_method0(py, "encode")?;
            let b: Vec<u8> = b.extract(py)?;
            out.put(&b);
            Ok(())
        });
        self.keep(r);
    }

    fn snapshot(&self) -> Py<PyAny> {
        Python::attach(|py| match self.obj.call_method0(py, "snapshot") {
            Ok(s) => s,
            Err(e) => {
                self.error.borrow_mut().get_or_insert(e);
                py.None()
            }
        })
    }

    fn restore(&mut self, s: &Py<PyAny>) {
        let r = Python::attach(|py| {
            self.obj
                .call_method1(py, "restore", (s.clone_ref(py),))
                .map(|_| ())
        });
        self.keep(r);
    }
}

/// A world, its input tape and hashed checkpoints.
#[pyclass(module = "tick_tape", unsendable)]
struct Tape(tt::Tape<PyWorld>);

impl Tape {
    fn raise(&self) -> PyResult<()> {
        match self.0.world().error.borrow_mut().take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

#[pymethods]
impl Tape {
    #[new]
    #[pyo3(signature = (world, every=60))]
    fn new(world: Py<PyAny>, every: u64) -> PyResult<Self> {
        let t = tt::Tape::new(
            PyWorld {
                obj: world,
                error: RefCell::new(None),
            },
            every,
        )
        .map_err(err)?;
        let t = Self(t);
        t.raise()?;
        Ok(t)
    }

    /// Schedule an input on a tick (not in the past).
    fn schedule(&mut self, tick: u64, item: Py<PyAny>) -> PyResult<()> {
        self.0.schedule(tick, item).map_err(err)
    }

    /// Run n ticks.
    fn run(&mut self, n: u64) -> PyResult<()> {
        self.0.run(n).map_err(err)?;
        self.raise()
    }

    /// Run until the tick count reaches `tick`.
    fn run_to(&mut self, tick: u64) -> PyResult<()> {
        self.0.run_to(tick);
        self.raise()
    }

    /// Restore the nearest snapshot at or before `tick` and replay forward.
    fn rewind(&mut self, tick: u64) -> PyResult<()> {
        self.0.rewind(tick).map_err(err)?;
        self.raise()
    }

    #[getter]
    fn tick(&self) -> u64 {
        self.0.tick()
    }

    /// The Python world object.
    #[getter]
    fn world(&self, py: Python<'_>) -> Py<PyAny> {
        self.0.world().obj.clone_ref(py)
    }

    /// {tick: sha256 bytes}
    fn checkpoints<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (t, h) in self.0.checkpoints() {
            d.set_item(t, PyBytes::new(py, h))?;
        }
        Ok(d)
    }

    fn state_hash<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let h = self.0.state_hash();
        self.raise()?;
        Ok(PyBytes::new(py, &h))
    }

    /// Head of the checkpoint log as an honest-core chain.
    fn log_head<'py>(&self, py: Python<'py>, domain: &[u8]) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.0.log_chain(domain).head())
    }
}

fn to_log(d: BTreeMap<u64, Vec<u8>>) -> PyResult<BTreeMap<u64, honest_core::Digest>> {
    d.into_iter()
        .map(|(t, h)| {
            let h: honest_core::Digest = h
                .try_into()
                .map_err(|_| PyValueError::new_err("a hash is 32 bytes"))?;
            Ok((t, h))
        })
        .collect()
}

/// Compare two checkpoint logs ({tick: hash}).
/// Returns {"identical", "common", "first_mismatch", "uncompared"}.
#[pyfunction]
fn compare<'py>(
    py: Python<'py>,
    a: BTreeMap<u64, Vec<u8>>,
    b: BTreeMap<u64, Vec<u8>>,
) -> PyResult<Bound<'py, PyDict>> {
    let c = tt::compare(&to_log(a)?, &to_log(b)?);
    let d = PyDict::new(py);
    d.set_item("identical", c.identical)?;
    d.set_item("common", c.common)?;
    d.set_item("first_mismatch", c.first_mismatch)?;
    d.set_item("uncompared", c.uncompared)?;
    Ok(d)
}

/// Frame times for a frame cap, carrying the remainder: max(n, fps) frames.
#[pyfunction]
#[pyo3(signature = (fps, n=0))]
fn cap_schedule(fps: u64, n: u64) -> Vec<u64> {
    tt::cap_schedule_n(fps, n)
}

#[pymodule]
fn tick_tape(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Pacer>()?;
    m.add_class::<Tape>()?;
    m.add_function(wrap_pyfunction!(compare, m)?)?;
    m.add_function(wrap_pyfunction!(cap_schedule, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
