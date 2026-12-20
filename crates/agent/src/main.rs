use wyrmwatch_core::State;

fn main() {
    let state = State::Pending;
    println!("wyrmwatch-agent {}", env!("CARGO_PKG_VERSION"));
    println!("state: {state:?}; collecting: {}", state.collects());
    println!("Discovery, enrolment and reporting are not built yet. See docs/PROTOCOL.md.");
}
