fn reuse(action: daemon_domain::approval::ApprovedAction) {
    let _ = action.into_args_for("volume");
    let _ = action.into_args_for("volume");
}

fn main() {}
