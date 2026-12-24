mod protocol;
mod tools;

use std::io;

pub use tools::Assistant;

pub fn serve(assistant: &Assistant) -> io::Result<()> {
    let served = protocol::serve(assistant, io::stdin().lock(), io::stdout().lock());
    raica_drivers::close_own_tunnels();
    served
}
