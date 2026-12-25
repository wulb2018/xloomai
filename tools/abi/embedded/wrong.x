/// Deliberately incompatible input for the same tool and strand.
strand Ledger @1 {
    /// Incompatible input type.
    /// delta: Boolean input.
    tool change(delta: Bool) -> I64 {
        if delta {
            return 1
        }
        return 0
    }

    /// Same read signature.
    tool current() -> I64 {
        return 0
    }
}
