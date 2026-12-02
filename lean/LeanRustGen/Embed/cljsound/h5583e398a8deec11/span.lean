namespace span

def containsByte (start stop cursor : Nat) : Bool :=
  (start <= cursor) && (cursor < stop)

theorem containsByte_iff (start stop cursor : Nat) :
    containsByte start stop cursor = true ↔ start ≤ cursor ∧ cursor < stop := by
  simp [containsByte]

end span
