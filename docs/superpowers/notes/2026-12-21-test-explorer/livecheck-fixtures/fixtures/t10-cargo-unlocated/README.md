# t10-cargo-unlocated

A Cargo lib whose only test is macro-generated, so the bounded source scan
cannot assign a location. Used to exercise the visible locations-unavailable
note and the Cargo owning-target file fallback.
