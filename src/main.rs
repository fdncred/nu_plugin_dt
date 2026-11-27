use nu_plugin::{MsgPackSerializer, serve_plugin};
use nu_plugin_dt::DtPlugin;

fn main() {
    serve_plugin(&DtPlugin, MsgPackSerializer);
}
