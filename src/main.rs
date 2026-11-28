use nu_plugin::serve_plugin;
use nu_plugin_dt::DtPlugin;

fn main() {
    serve_plugin(&DtPlugin, nu_plugin::MsgPackSerializer);
}
