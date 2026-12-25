/// Accumulate signed changes in this instance.
strand Ledger @1 {
    var total: I64 = 11

    /// Apply one weighted change and return the new total.
    /// delta: Signed change.
    tool change(delta: I64) -> I64 {
        set total = total + (delta * 3)
        return total
    }

    /// Read without changing the total.
    tool current() -> I64 {
        return total
    }
}
