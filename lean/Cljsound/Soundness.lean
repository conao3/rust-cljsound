import Cljsound.Api
import Cljsound.Semantics

namespace Cljsound

def eraseKey (key : String) (entries : List (String × Val)) : List (String × Val) :=
  entries.filter fun entry => entry.1 != key

theorem lookup_cons_ne {k k' : String} {x : β} {l : List (String × β)} (h : k' ≠ k) :
    ((k, x) :: l).lookup k' = l.lookup k' := by
  have hb : (k' == k) = false := by simp [h]
  simp [List.lookup, hb]

theorem lookup_eraseKey_self (key : String) (entries : List (String × Val)) :
    (eraseKey key entries).lookup key = none := by
  induction entries with
  | nil => rfl
  | cons entry rest ih =>
    obtain ⟨k, x⟩ := entry
    by_cases h : k = key
    · simpa [eraseKey, h] using ih
    · have hs : eraseKey key ((k, x) :: rest) = (k, x) :: eraseKey key rest := by
        simp [eraseKey, h]
      rw [hs, lookup_cons_ne (Ne.symm h), ih]

theorem lookup_eraseKey_ne {k key : String} (h : k ≠ key) (entries : List (String × Val)) :
    (eraseKey key entries).lookup k = entries.lookup k := by
  induction entries with
  | nil => rfl
  | cons entry rest ih =>
    obtain ⟨k', x⟩ := entry
    by_cases hk : k' = key
    · subst k'
      rw [lookup_cons_ne h, ← ih]
      simp [eraseKey]
    · have hs : eraseKey key ((k', x) :: rest) = (k', x) :: eraseKey key rest := by
        simp [eraseKey, hk]
      rw [hs]
      simp only [List.lookup, ih]

theorem eraseKey_of_lookup_none {key : String} {entries : List (String × Val)}
    (h : entries.lookup key = none) : eraseKey key entries = entries := by
  induction entries with
  | nil => rfl
  | cons entry rest ih =>
    obtain ⟨k, x⟩ := entry
    by_cases hk : key = k
    · simp [List.lookup, hk] at h
    · rw [lookup_cons_ne hk] at h
      have hs : eraseKey key ((k, x) :: rest) = (k, x) :: eraseKey key rest := by
        simp [eraseKey, Ne.symm hk]
      rw [hs, ih h]

theorem getValue_eraseKey_self (key : String) (entries : List (String × Val)) (d : Val) :
    getValue (.hmap (eraseKey key entries)) (.kw key) d = d := by
  simp [getValue, lookup_eraseKey_self]

theorem getValue_eraseKey_ne {k key : String} (h : k ≠ key) (entries : List (String × Val))
    (d : Val) :
    getValue (.hmap (eraseKey key entries)) (.kw k) d = getValue (.hmap entries) (.kw k) d := by
  simp [getValue, lookup_eraseKey_ne h]

theorem lookup_assocEntries_self (key : String) (v : Val) (entries : List (String × Val)) :
    (assocEntries key v entries).lookup key = some v := by
  induction entries with
  | nil => simp [assocEntries]
  | cons entry rest ih =>
    obtain ⟨k, x⟩ := entry
    by_cases h : key = k
    · simp [assocEntries, h]
    · have hb : (key == k) = false := beq_eq_false_iff_ne.mpr h
      simp [assocEntries, List.lookup, hb, ih]

theorem lookup_assocEntries_ne {k key : String} (h : k ≠ key) (v : Val)
    (entries : List (String × Val)) :
    (assocEntries key v entries).lookup k = entries.lookup k := by
  induction entries with
  | nil => simp [assocEntries, lookup_cons_ne h]
  | cons entry rest ih =>
    obtain ⟨k', x⟩ := entry
    by_cases hk : key = k'
    · subst k'
      simp [assocEntries, lookup_cons_ne h]
    · have hb : (key == k') = false := beq_eq_false_iff_ne.mpr hk
      simp only [assocEntries, hb, Bool.false_eq_true, ite_false, List.lookup, ih]

theorem eraseKey_assocEntries_self (key : String) (v : Val) (entries : List (String × Val)) :
    eraseKey key (assocEntries key v entries) = eraseKey key entries := by
  induction entries with
  | nil => simp [assocEntries, eraseKey]
  | cons entry rest ih =>
    obtain ⟨k, x⟩ := entry
    by_cases h : key = k
    · simp [assocEntries, eraseKey, h]
    · have hb : (key == k) = false := beq_eq_false_iff_ne.mpr h
      simp only [eraseKey] at ih
      simp [assocEntries, eraseKey, hb, ih, List.filter_cons]

theorem eraseKey_assocEntries_ne {k key : String} (h : k ≠ key) (v : Val)
    (entries : List (String × Val)) :
    eraseKey k (assocEntries key v entries) = assocEntries key v (eraseKey k entries) := by
  induction entries with
  | nil => simp [assocEntries, eraseKey, Ne.symm h]
  | cons entry rest ih =>
    obtain ⟨k', x⟩ := entry
    simp only [eraseKey] at ih
    by_cases hk : key = k'
    · subst k'
      simp [assocEntries, eraseKey, Ne.symm h]
    · have hb : (key == k') = false := beq_eq_false_iff_ne.mpr hk
      by_cases he : k' = k
      · subst k'
        simp [assocEntries, eraseKey, hb, ih]
      · simp [assocEntries, eraseKey, hb, he, ih]

/-- Map types describe key lookups, so the order of a map's entries is irrelevant.
The tail of a field is a type of the map without that field's key. -/
def HasType (v : Val) : Ty → Prop
  | .never => False
  | .nil => v = .nil
  | .bool => ∃ b, v = .bool b
  | .int64 => ∃ i, v = .int64 i
  | .str => ∃ s, v = .str s
  | .kw => ∃ k, v = .kw k
  | .kwLit k => v = .kw k
  | .hmapNil => v = .hmap []
  | .hmapOpen => ∃ entries, v = .hmap entries
  | .hmapCons key field rest => ∃ entries, v = .hmap entries ∧
    (∃ value, entries.lookup key = some value ∧ HasType value field) ∧
    HasType (.hmap (eraseKey key entries)) rest
  | .hmapOpt key field rest => ∃ entries, v = .hmap entries ∧
    (∀ value, entries.lookup key = some value → HasType value field) ∧
    HasType (.hmap (eraseKey key entries)) rest
  | .vector elem => ∃ items, v = .vector items ∧ ∀ x ∈ items, HasType x elem
  | .seq elem => ∃ items, v = .seq items ∧ ∀ x ∈ items, HasType x elem
  | .union l r => HasType v l ∨ HasType v r

private theorem lookup_eraseKey_congr {l r : List (String × Val)}
    (h : ∀ k, l.lookup k = r.lookup k) (key k : String) :
    (eraseKey key l).lookup k = (eraseKey key r).lookup k := by
  by_cases hk : k = key
  · subst k; rw [lookup_eraseKey_self, lookup_eraseKey_self]
  · rw [lookup_eraseKey_ne hk, lookup_eraseKey_ne hk, h]

/-- Maps with the same lookups have the same types, whatever the order of their entries. -/
theorem hasType_hmap_congr {l r : List (String × Val)} {t : Ty}
    (h : ∀ k, l.lookup k = r.lookup k) (hl : HasType (.hmap l) t) : HasType (.hmap r) t := by
  induction t generalizing l r with
  | hmapNil =>
    cases Val.hmap.inj hl
    cases r with
    | nil => rfl
    | cons entry rest => simpa [List.lookup] using h entry.1
  | hmapOpen => exact ⟨r, rfl⟩
  | hmapCons key field rest _ ih =>
    obtain ⟨_, he, ⟨value, hLookup, hValue⟩, hRest⟩ := hl
    cases he
    exact ⟨r, rfl, ⟨value, by rw [← h, hLookup], hValue⟩, ih (lookup_eraseKey_congr h key) hRest⟩
  | hmapOpt key field rest _ ih =>
    obtain ⟨_, he, hValue, hRest⟩ := hl
    cases he
    exact ⟨r, rfl, by simpa [h] using hValue, ih (lookup_eraseKey_congr h key) hRest⟩
  | union a b ia ib => exact hl.imp (ia h) (ib h)
  | _ => simp [HasType] at hl

@[simp] theorem hasType_join (v : Val) (l r : Ty) :
    HasType v (join l r) ↔ HasType v l ∨ HasType v r := by
  unfold join
  split
  · rename_i h
    simp [h, HasType]
  · split
    · rename_i h
      simp [h, HasType]
    · split
      · rename_i h
        simp [h.2]
      · rfl

theorem coverage_empty {t : Ty} (h : intCoverage t = .empty) (v : Val) :
    ¬ HasType v t := by
  induction t with
  | union l r il ir =>
    simp only [intCoverage] at h
    cases hl : intCoverage l <;> cases hr : intCoverage r <;>
      simp_all [Coverage.combine, HasType]
  | never => simp [HasType]
  | _ => simp [intCoverage] at h

theorem coverage_all {t : Ty} {v : Val} (h : intCoverage t = .all) (hv : HasType v t) :
    HasType v .int64 := by
  induction t with
  | union l r il ir =>
    simp only [intCoverage] at h
    have el : intCoverage l = .empty → ¬ HasType v l := fun e => coverage_empty e v
    have er : intCoverage r = .empty → ¬ HasType v r := fun e => coverage_empty e v
    cases hl : intCoverage l <;> cases hr : intCoverage r <;>
      simp_all [Coverage.combine, HasType]
    exact hv.elim il ir
  | int64 => exact hv
  | _ => simp [intCoverage] at h

theorem coverage_none {t : Ty} (h : intCoverage t = .none) (n : Int64) :
    ¬ HasType (.int64 n) t := by
  induction t with
  | union l r il ir =>
    simp only [intCoverage] at h
    have el : intCoverage l = .empty → ¬ HasType (.int64 n) l :=
      fun e => coverage_empty e (.int64 n)
    have er : intCoverage r = .empty → ¬ HasType (.int64 n) r :=
      fun e => coverage_empty e (.int64 n)
    cases hl : intCoverage l <;> cases hr : intCoverage r <;>
      simp_all [Coverage.combine, HasType]
  | never | int64 => simp [intCoverage] at h
  | _ => simp [HasType]

theorem keepNil_sound {t : Ty} {v : Val} {b : Bool}
    (ht : HasType v t) (hb : v.isNil = b) : HasType v (keepNil b t) := by
  induction t with
  | never => contradiction
  | union l r il ir =>
    simpa [keepNil] using (show HasType v (keepNil b l) ∨ HasType v (keepNil b r) from
      ht.elim (fun h => .inl (il h)) (fun h => .inr (ir h)))
  | _ =>
    cases v <;> cases b <;> simp_all [keepNil, HasType, Val.isNil]

theorem keepFalsy_sound {t : Ty} {v : Val}
    (ht : HasType v t) (hb : v.truthy = false) : HasType v (keepFalsy t) := by
  induction t with
  | union l r il ir =>
    simpa [keepFalsy] using (show HasType v (keepFalsy l) ∨ HasType v (keepFalsy r) from
      ht.elim (fun h => .inl (il h)) (fun h => .inr (ir h)))
  | _ => cases v <;> simp_all [keepFalsy, HasType, Val.truthy]

theorem lookupTy_sound {v d : Val} {t dt : Ty} (k : String)
    (hv : HasType v t) (hd : HasType d dt) (hOpen : lookupHitsOpen k t = false) :
    HasType (getValue v (.kw k) d) (lookupTy k dt t) := by
  induction t generalizing v with
  | never => contradiction
  | hmapOpen => simp [lookupHitsOpen] at hOpen
  | union l r il ir =>
    simp [lookupHitsOpen] at hOpen
    simpa [lookupTy] using
      (show HasType (getValue v (.kw k) d) (lookupTy k dt l) ∨
          HasType (getValue v (.kw k) d) (lookupTy k dt r) from
        hv.elim (fun h => .inl (il h hOpen.1)) (fun h => .inr (ir h hOpen.2)))
  | hmapCons key field rest _ ih =>
    obtain ⟨entries, rfl, ⟨value, hLookup, hValue⟩, hRest⟩ := hv
    by_cases h : k = key
    · subst k
      simp [lookupTy, getValue, hLookup, hValue]
    · have he : (k == key) = false := beq_eq_false_iff_ne.mpr h
      simp [lookupHitsOpen, he] at hOpen
      simpa [lookupTy, he, getValue_eraseKey_ne h] using ih hRest hOpen
  | hmapOpt key field rest _ ih =>
    obtain ⟨entries, rfl, hValue, hRest⟩ := hv
    by_cases h : k = key
    · subst k
      cases hLookup : entries.lookup key with
      | none => simp [lookupTy, getValue, hLookup, hd]
      | some value => simp [lookupTy, getValue, hLookup, hValue value hLookup]
    · have he : (k == key) = false := beq_eq_false_iff_ne.mpr h
      simp [lookupHitsOpen, he] at hOpen
      simpa [lookupTy, he, getValue_eraseKey_ne h] using ih hRest hOpen
  | _ => cases v <;> simp_all [lookupTy, getValue, HasType]

theorem anyKeyTy_sound {v d : Val} {t dt : Ty} (k : String)
    (hv : HasType v t) (hd : HasType d dt) (hOpen : mayHaveOpenMap t = false) :
    HasType (getValue v (.kw k) d) (anyKeyTy dt t) := by
  induction t generalizing v with
  | never => contradiction
  | hmapOpen => simp [mayHaveOpenMap] at hOpen
  | union l r il ir =>
    simp [mayHaveOpenMap] at hOpen
    simpa [anyKeyTy] using
      (show HasType (getValue v (.kw k) d) (anyKeyTy dt l) ∨
          HasType (getValue v (.kw k) d) (anyKeyTy dt r) from
        hv.elim (fun h => .inl (il h hOpen.1)) (fun h => .inr (ir h hOpen.2)))
  | hmapCons key field rest _ ih =>
    obtain ⟨entries, rfl, ⟨value, hLookup, hValue⟩, hRest⟩ := hv
    simp [mayHaveOpenMap] at hOpen
    by_cases h : k = key
    · subst k
      simp [anyKeyTy, getValue, hLookup, hValue]
    · have hr := ih hRest hOpen
      rw [getValue_eraseKey_ne h] at hr
      simp [anyKeyTy, hr]
  | hmapOpt key field rest _ ih =>
    obtain ⟨entries, rfl, hValue, hRest⟩ := hv
    simp [mayHaveOpenMap] at hOpen
    have hr := ih hRest hOpen
    by_cases h : k = key
    · subst k
      cases hLookup : entries.lookup key with
      | none =>
        rw [getValue_eraseKey_self] at hr
        simp [anyKeyTy, getValue, hLookup, hr]
      | some value => simp [anyKeyTy, getValue, hLookup, hValue value hLookup]
    · rw [getValue_eraseKey_ne h] at hr
      simp [anyKeyTy, hr]
  | _ => cases v <;> simp_all [anyKeyTy, getValue, HasType]

theorem getTy_sound {v k d : Val} {t kt dt : Ty}
    (hv : HasType v t) (hk : HasType k kt) (hd : HasType d dt)
    (hOpen : mayLookupOpenMap t kt = false) :
    HasType (getValue v k d) (getTy t dt kt) := by
  induction kt with
  | never => contradiction
  | union l r il ir =>
    simp [mayLookupOpenMap] at hOpen
    simpa [getTy] using
      (show HasType (getValue v k d) (getTy t dt l) ∨
          HasType (getValue v k d) (getTy t dt r) from
        hk.elim (fun h => .inl (il h hOpen.1)) (fun h => .inr (ir h hOpen.2)))
  | kw =>
    obtain ⟨key, rfl⟩ := hk
    exact anyKeyTy_sound key hv hd hOpen
  | kwLit key =>
    change k = .kw key at hk
    subst k
    exact lookupTy_sound key hv hd hOpen
  | _ =>
    have ht : t ≠ .never := by
      intro h
      subst t
      exact hv
    cases k <;> cases v <;> simp_all [getTy, getValue, HasType]

theorem refineLookup_sound {v : Val} {t : Ty} (key : String) {onlyNil : Bool}
    (hv : HasType v t) (htest : (getValue v (.kw key) .nil).isNil = onlyNil) :
    HasType v (refineLookup key onlyNil t) := by
  induction t generalizing v with
  | never => contradiction
  | hmapOpen => simpa [refineLookup] using hv
  | union l r il ir =>
    simpa [refineLookup] using
      (show HasType v (refineLookup key onlyNil l) ∨
          HasType v (refineLookup key onlyNil r) from
        hv.elim (fun h => .inl (il h htest)) (fun h => .inr (ir h htest)))
  | hmapCons k field rest _ ih =>
    obtain ⟨entries, rfl, ⟨value, hLookup, hValue⟩, hRest⟩ := hv
    by_cases eq : key = k
    · subst k
      have h := keepNil_sound hValue (by simpa [getValue, hLookup] using htest)
      have ne : keepNil onlyNil field ≠ .never := fun he => by simp [he, HasType] at h
      simpa only [refineLookup, beq_self_eq_true, ite_true, ne, ite_false] using
        (show HasType (.hmap entries) (.hmapCons key (keepNil onlyNil field) rest)
          from ⟨entries, rfl, ⟨value, hLookup, h⟩, hRest⟩)
    · have he : (key == k) = false := beq_eq_false_iff_ne.mpr eq
      have h := ih hRest (by rwa [getValue_eraseKey_ne eq])
      have ne : refineLookup key onlyNil rest ≠ .never := fun he => by simp [he, HasType] at h
      simpa only [refineLookup, he, Bool.false_eq_true, ite_false, ne] using
        (show HasType (.hmap entries) (.hmapCons k field (refineLookup key onlyNil rest))
          from ⟨entries, rfl, ⟨value, hLookup, hValue⟩, h⟩)
  | hmapOpt k field rest _ ih =>
    obtain ⟨entries, rfl, hValue, hRest⟩ := hv
    by_cases eq : key = k
    · subst k
      cases onlyNil with
      | true =>
        simp only [refineLookup, beq_self_eq_true, ite_true]
        refine ⟨entries, rfl, fun value hLookup => ?_, hRest⟩
        exact keepNil_sound (hValue value hLookup) (by simpa [getValue, hLookup] using htest)
      | false =>
        cases hLookup : entries.lookup key with
        | none => simp [getValue, hLookup, Val.isNil] at htest
        | some value =>
          have h := keepNil_sound (hValue value hLookup)
            (by simpa [getValue, hLookup] using htest)
          have ne : keepNil false field ≠ .never := fun he => by simp [he, HasType] at h
          simpa only [refineLookup, beq_self_eq_true, ite_true, Bool.false_eq_true, ite_false,
            ne] using
            (show HasType (.hmap entries) (.hmapCons key (keepNil false field) rest)
              from ⟨entries, rfl, ⟨value, hLookup, h⟩, hRest⟩)
    · have he : (key == k) = false := beq_eq_false_iff_ne.mpr eq
      have h := ih hRest (by rwa [getValue_eraseKey_ne eq])
      have ne : refineLookup key onlyNil rest ≠ .never := fun he => by simp [he, HasType] at h
      simpa only [refineLookup, he, Bool.false_eq_true, ite_false, ne] using
        (show HasType (.hmap entries) (.hmapOpt k field (refineLookup key onlyNil rest))
          from ⟨entries, rfl, hValue, h⟩)
  | _ => cases v <;> cases onlyNil <;> simp_all [refineLookup, HasType, getValue, Val.isNil]

def MatchesEnv (venv : VEnv) (tenv : TEnv) : Prop :=
  ∀ (i : Nat) (t : Ty), tenv[i]?.join = some t → ∃ v, venv[i]? = some v ∧ HasType v t

theorem MatchesEnv.cons {venv : VEnv} {tenv : TEnv} {v : Val} {t : Ty}
    (hEnv : MatchesEnv venv tenv) (hType : HasType v t) :
    MatchesEnv (v :: venv) (some t :: tenv) := by
  intro i ty hi
  cases i with
  | zero =>
    simp at hi
    subst ty
    exact ⟨v, rfl, hType⟩
  | succ i => exact hEnv i ty hi

theorem constrain_sound {venv : VEnv} {tenv : TEnv} {i : Nat} {v : Val} {f : Ty → Ty}
    (hEnv : MatchesEnv venv tenv) (hValue : venv[i]? = some v)
    (hRefine : ∀ t, HasType v t → HasType v (f t)) :
    MatchesEnv venv (constrain tenv i f) := by
  intro j new hnew
  by_cases eq : i = j
  · subst j
    simp only [constrain, List.getElem?_modify_eq] at hnew
    cases ht : tenv[i]? with
    | none => simp [ht] at hnew
    | some slot =>
      cases slot with
      | none => simp [ht] at hnew
      | some t =>
        simp [ht] at hnew
        obtain ⟨actual, ha, hType⟩ := hEnv i t (by simp [ht])
        rw [hValue, Option.some.injEq] at ha
        subst actual
        subst new
        exact ⟨v, hValue, hRefine t hType⟩
  · apply hEnv j new
    simpa [constrain, List.getElem?_modify_ne _ _ eq] using hnew

theorem run_bare (venv : VEnv) (e : CoreExpr) : run venv e.bare = run venv e := by
  induction e with
  | «at» _ _ ih => exact ih
  | _ => rfl

theorem refineAtom_sound {venv : VEnv} {tenv : TEnv} {test : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv test = .ok v) :
    MatchesEnv venv (refineAtom tenv test v.truthy) := by
  cases test <;> simp only [refineAtom] <;> try exact hEnv
  case var i =>
    cases hv : venv[i]? with
    | none => simp [run, hv] at hRun
    | some value =>
      simp [run, hv] at hRun
      subst v
      cases hTruth : value.truthy
      · simp only [Bool.false_eq_true, ite_false]
        exact constrain_sound hEnv hv (fun _ h => keepFalsy_sound h hTruth)
      · simp only [ite_true]
        apply constrain_sound hEnv hv
        intro t hType
        apply keepNil_sound hType
        cases value <;> simp_all [Val.truthy, Val.isNil]
  case someQ arg =>
    simp only [run] at hRun
    rw [← run_bare venv arg] at hRun
    cases ha : arg.bare <;> try exact hEnv
    case var i =>
      cases hv : venv[i]? with
      | none => simp [ha, run, hv, Except.bind] at hRun
      | some value =>
        simp [ha, run, hv, Except.bind] at hRun
        subst v
        apply constrain_sound hEnv hv
        intro t hType
        exact keepNil_sound hType (by simp [Val.truthy])
    case get m k d =>
      cases hm : m.bare <;> simp only [hm] <;> try exact hEnv
      case var i =>
        cases hk : k.bare <;> try exact hEnv
        case kw key =>
          cases hd : d.bare <;> try exact hEnv
          case nil =>
            simp only [ha, run] at hRun
            rw [← run_bare venv m, ← run_bare venv k, ← run_bare venv d, hm, hk, hd] at hRun
            cases hv : venv[i]? with
            | none => simp [run, hv, Except.bind] at hRun
            | some value =>
              simp [run, hv, Except.bind, getOutcome] at hRun
              subst v
              apply constrain_sound hEnv hv
              intro t hType
              exact refineLookup_sound key hType (by simp [Val.truthy])

/-- Occurrence-typing soundness: if `test` evaluates to `v`, every refinement
`refineEnv` derives for the truthiness of `v` holds of the runtime environment. -/
theorem refineEnv_sound {venv : VEnv} {tenv : TEnv} {test : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv test = .ok v) :
    MatchesEnv venv (refineEnv tenv test v.truthy) := by
  induction test generalizing tenv v with
  | «at» _ e ih => exact ih hEnv hRun
  | notE arg ih =>
    cases ha : run venv arg with
    | error _ => simp [run, ha, Except.bind] at hRun
    | ok a =>
      simp [run, ha, Except.bind] at hRun
      subst v
      simpa [refineEnv, Val.truthy] using ih hEnv ha
  | andE left right il ir =>
    cases ha : run venv left with
    | error _ => simp [run, ha, Except.bind] at hRun
    | ok a =>
      simp only [run, ha, Except.bind] at hRun
      cases hTruth : v.truthy
      · simpa [refineEnv] using hEnv
      · have hl := il hEnv ha
        cases ht : a.truthy <;> simp only [ht] at hRun hl
        · injection hRun with eq
          subst v
          simp [ht] at hTruth
        · simpa [refineEnv, hTruth] using ir hl hRun
  | orE left right il ir =>
    cases ha : run venv left with
    | error _ => simp [run, ha, Except.bind] at hRun
    | ok a =>
      simp only [run, ha, Except.bind] at hRun
      cases hTruth : v.truthy
      · have hl := il hEnv ha
        cases ht : a.truthy <;> simp only [ht] at hRun hl
        · simpa [refineEnv, hTruth] using ir hl hRun
        · injection hRun with eq
          subst v
          simp [ht] at hTruth
      · simpa [refineEnv] using hEnv
  | _ => exact refineAtom_sound hEnv hRun

theorem refineEnv_sound_true {venv : VEnv} {tenv : TEnv} {test : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv test = .ok v) (h : v.truthy = true) :
    MatchesEnv venv (refineEnv tenv test true) := by
  simpa only [h] using refineEnv_sound hEnv hRun

theorem refineEnv_sound_false {venv : VEnv} {tenv : TEnv} {test : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv test = .ok v) (h : v.truthy = false) :
    MatchesEnv venv (refineEnv tenv test false) := by
  simpa only [h] using refineEnv_sound hEnv hRun

def Safe (outcome : Outcome) (ty : Ty) : Prop :=
  match outcome with
  | .ok v => HasType v ty
  | .error (.runtimeError _) => True
  | _ => False

theorem safe_bind {outcome : Outcome} {f : Val → Outcome} {a b : Ty}
    (h : Safe outcome a) (hf : ∀ v, HasType v a → outcome = .ok v → Safe (f v) b) :
    Safe (outcome.bind f) b := by
  cases outcome with
  | ok v => exact hf v h rfl
  | error err => cases err <;> exact h

theorem safe_join_left {outcome : Outcome} {l r : Ty} (h : Safe outcome l) :
    Safe outcome (join l r) := by
  cases outcome with
  | ok v => exact (hasType_join ..).mpr (.inl h)
  | error err => cases err <;> exact h

theorem safe_join_right {outcome : Outcome} {l r : Ty} (h : Safe outcome r) :
    Safe outcome (join l r) := by
  cases outcome with
  | ok v => exact (hasType_join ..).mpr (.inr h)
  | error err => cases err <;> exact h

theorem consVector_sound {x xs : Val} {a b : Ty}
    (hx : HasType x a) (hs : HasType xs (.vector b)) :
    Safe (consVector x xs) (.vector (join a b)) := by
  obtain ⟨items, rfl, hs⟩ := hs
  refine ⟨x :: items, rfl, ?_⟩
  intro y hy
  rcases List.mem_cons.mp hy with rfl | hy
  · exact (hasType_join ..).mpr (.inl hx)
  · exact (hasType_join ..).mpr (.inr (hs y hy))

private theorem collectionItems_sound (op : CollectionOp) (value : Val) {items : List Val} {t : Ty}
    (h : ∀ x ∈ items, HasType x t) :
    Safe (.ok (match op with
      | .last => items.reverse.headD .nil
      | .vec => .vector items
      | .seq => if items.isEmpty then .nil else .seq items
      | .test p => .bool (p.apply value)
      | .containsKey _ => .bool false
      | .first => items.headD .nil
      | .rest => .seq items.tail
      | .next => if items.tail.isEmpty then .nil else .seq items.tail
      | .count => .int64 (Int64.ofNat items.length)))
      (itemsTy op t) := by
  have hTail : HasType (.seq items.tail) (.seq t) :=
    ⟨items.tail, rfl, fun x hx => h x (List.mem_of_mem_tail hx)⟩
  cases op with
  | first =>
    change HasType (items.headD .nil) (join t .nil)
    rw [hasType_join]
    cases items with
    | nil => exact .inr rfl
    | cons x xs => exact .inl (h x (by simp))
  | rest => exact hTail
  | next =>
    change HasType (if items.tail.isEmpty then .nil else .seq items.tail) (join (.seq t) .nil)
    rw [hasType_join]
    split
    · exact .inr rfl
    · exact .inl hTail
  | last =>
    change HasType (items.reverse.headD .nil) (join t .nil)
    rw [hasType_join]
    cases hr : items.reverse with
    | nil => exact .inr rfl
    | cons x xs =>
      have hx : x ∈ items.reverse := by simp [hr]
      exact .inl (h x (List.mem_reverse.mp hx))
  | vec => exact ⟨items, rfl, h⟩
  | seq =>
    change HasType (if items.isEmpty then .nil else .seq items) (join (.seq t) .nil)
    rw [hasType_join]
    split
    · exact .inr rfl
    · exact .inl ⟨items, rfl, h⟩
  | count | test | containsKey => exact ⟨_, rfl⟩

theorem collectionValue_sound {op : CollectionOp} {val : Val} {input output : Ty}
    (h : collectionTy op input = some output) (hv : HasType val input) :
    Safe (collectionValue op val) output := by
  induction input generalizing output with
  | never => exact hv.elim
  | union l r il ir =>
    cases hl : collectionTy op l <;> cases hr : collectionTy op r <;>
      simp [collectionTy, hl, hr] at h
    subst output
    exact hv.elim (fun h => safe_join_left (il hl h)) (fun h => safe_join_right (ir hr h))
  | vector t =>
    obtain ⟨items, rfl, hv⟩ := hv
    simp [collectionTy] at h
    subst output
    exact collectionItems_sound op (.vector items) hv
  | seq t =>
    obtain ⟨items, rfl, hv⟩ := hv
    have hs := collectionItems_sound op (.seq items) hv
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact hs
  | nil =>
    change val = .nil at hv
    subst val
    cases op <;> simp [collectionTy] at h <;> subst output
    · rfl
    · exact ⟨[], rfl, by simp⟩
    · rfl
    · exact ⟨_, rfl⟩
    · rfl
    · exact ⟨[], rfl, by simp⟩
    · rfl
    · exact ⟨_, rfl⟩
    · exact ⟨_, rfl⟩
  | str =>
    obtain ⟨s, rfl⟩ := hv
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩
  | hmapNil =>
    change val = .hmap [] at hv
    subst val
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩
  | hmapOpen =>
    obtain ⟨entries, rfl⟩ := hv
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩
  | hmapCons | hmapOpt =>
    obtain ⟨entries, rfl, _, _⟩ := hv
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩
  | bool | int64 | kw =>
    obtain ⟨_, rfl⟩ := hv
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩
  | kwLit k =>
    change val = .kw k at hv
    subst val
    cases op <;> simp [collectionTy] at h <;> subst output <;> exact ⟨_, rfl⟩

private theorem checkedLong_sound (n : Int) : Safe (checkedLong n) .int64 := by
  unfold checkedLong
  split
  · exact ⟨_, rfl⟩
  · trivial

theorem numericValue_sound {op : NumericOp} {l r : Val}
    (hl : HasType l .int64) (hr : HasType r .int64) :
    Safe (numericValue op l r) op.resultTy := by
  obtain ⟨a, rfl⟩ := hl
  obtain ⟨b, rfl⟩ := hr
  cases op <;> first | apply checkedLong_sound | exact ⟨_, rfl⟩

private theorem numericResult_definite {op : NumericOp} {a b : Ty} {l r : Val}
    {contextual : Bool} {code : String} {expected actual : Option Ty}
    (hl : HasType l a) (hr : HasType r b)
    (ht : (numericResult op a b contextual).verdict = .definiteTypeError code expected actual) :
    numericValue op l r = .error (.typeError op.name) := by
  have hn : ¬ (HasType l .int64 ∧ HasType r .int64) := by
    rintro ⟨⟨x, rfl⟩, ⟨y, rfl⟩⟩
    cases ha : intCoverage a <;> cases hb : intCoverage b <;>
      simp [numericResult, result, ha, hb, Coverage.product] at ht
    all_goals first | exact coverage_none ha x hl | exact coverage_none hb y hr
  cases l <;> cases r <;> try rfl
  exact (hn ⟨⟨_, rfl⟩, ⟨_, rfl⟩⟩).elim

theorem conjValue_sound {v x : Val} {a b out : Ty}
    (hv : HasType v a) (hx : HasType x b) (ht : conjTy b a = some out) :
    Safe (conjValue v x) out := by
  induction a generalizing out with
  | never => exact hv.elim
  | union l r il ir =>
    cases hl : conjTy b l <;> cases hr : conjTy b r <;> simp [conjTy, hl, hr] at ht
    subst out
    exact hv.elim (fun h => safe_join_left (il h hl)) (fun h => safe_join_right (ir h hr))
  | nil =>
    change v = .nil at hv
    subst v
    simp [conjTy] at ht
    subst out
    exact ⟨[x], rfl, by simpa⟩
  | vector t | seq t =>
    obtain ⟨items, rfl, hv⟩ := hv
    simp [conjTy] at ht
    subst out
    first
      | refine ⟨items ++ [x], rfl, ?_⟩
        intro y hy
        rcases List.mem_append.mp hy with hy | hy
        · exact (hasType_join ..).mpr (.inr (hv y hy))
        · simp at hy
          exact (hasType_join ..).mpr (.inl (hy ▸ hx))
      | refine ⟨x :: items, rfl, ?_⟩
        intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · exact (hasType_join ..).mpr (.inl hx)
        · exact (hasType_join ..).mpr (.inr (hv y hy))
  | _ => simp [conjTy] at ht

private theorem assocEntries_sound {key : String} {entries : List (String × Val)} {v : Val}
    {a b out : Ty} (hm : HasType (.hmap entries) a) (hv : HasType v b)
    (ht : assocTy key b a = some out) :
    HasType (.hmap (assocEntries key v entries)) out := by
  induction a generalizing entries out with
  | never => exact hm.elim
  | union l r il ir =>
    cases hl : assocTy key b l <;> cases hr : assocTy key b r <;>
      simp [assocTy, hl, hr] at ht
    subst out
    exact (hasType_join ..).mpr (hm.elim (fun h => .inl (il h hl)) (fun h => .inr (ir h hr)))
  | hmapNil =>
    have he : entries = [] := Val.hmap.inj hm
    subst entries
    simp [assocTy] at ht
    subst out
    exact ⟨_, rfl, ⟨v, by simp [assocEntries], hv⟩, by simp [assocEntries, eraseKey, HasType]⟩
  | hmapCons k field rest _ ih =>
    obtain ⟨es, he, ⟨old, hl, hh⟩, hr⟩ := hm
    cases he
    by_cases hk : key = k
    · subst k
      simp [assocTy] at ht
      subst out
      exact ⟨_, rfl, ⟨v, lookup_assocEntries_self .., hv⟩,
        by rwa [eraseKey_assocEntries_self]⟩
    · have hb : (key == k) = false := beq_eq_false_iff_ne.mpr hk
      simp [assocTy, hb] at ht
      obtain ⟨t, ht, rfl⟩ := ht
      exact ⟨_, rfl, ⟨old, by rw [lookup_assocEntries_ne (Ne.symm hk), hl], hh⟩,
        by rw [eraseKey_assocEntries_ne (Ne.symm hk)]; exact ih hr ht⟩
  | hmapOpt k field rest _ ih =>
    obtain ⟨es, he, hh, hr⟩ := hm
    cases he
    by_cases hk : key = k
    · subst k
      simp [assocTy] at ht
      subst out
      exact ⟨_, rfl, ⟨v, lookup_assocEntries_self .., hv⟩,
        by rwa [eraseKey_assocEntries_self]⟩
    · have hb : (key == k) = false := beq_eq_false_iff_ne.mpr hk
      simp [assocTy, hb] at ht
      obtain ⟨t, ht, rfl⟩ := ht
      exact ⟨_, rfl, by rwa [lookup_assocEntries_ne (Ne.symm hk)],
        by rw [eraseKey_assocEntries_ne (Ne.symm hk)]; exact ih hr ht⟩
  | hmapOpen => simp [assocTy] at ht
  | _ => simp [HasType] at hm

theorem assocValue_sound {key : String} {map v : Val} {a b out : Ty}
    (hm : HasType map a) (hv : HasType v b) (ht : assocTy key b a = some out) :
    Safe (assocValue map (.kw key) v) out := by
  induction a generalizing out with
  | never => exact hm.elim
  | union l r il ir =>
    cases hl : assocTy key b l <;> cases hr : assocTy key b r <;>
      simp [assocTy, hl, hr] at ht
    subst out
    exact hm.elim (fun h => safe_join_left (il h hl)) (fun h => safe_join_right (ir h hr))
  | nil =>
    change map = .nil at hm
    subst map
    simp [assocTy] at ht
    subst out
    exact ⟨_, rfl, ⟨v, by simp [List.lookup], hv⟩, by simp [eraseKey, HasType]⟩
  | hmapNil =>
    change map = .hmap [] at hm
    subst map
    exact assocEntries_sound (a := .hmapNil) rfl hv ht
  | hmapCons k field rest =>
    obtain ⟨entries, rfl, hh, hr⟩ := hm
    exact assocEntries_sound (a := .hmapCons k field rest) ⟨entries, rfl, hh, hr⟩ hv ht
  | hmapOpt k field rest =>
    obtain ⟨entries, rfl, hh, hr⟩ := hm
    exact assocEntries_sound (a := .hmapOpt k field rest) ⟨entries, rfl, hh, hr⟩ hv ht
  | _ => simp [assocTy] at ht

private theorem numericResult_sound {op : NumericOp} {a b ty : Ty} {l r : Val}
    {contextual : Bool} (hl : HasType l a) (hr : HasType r b)
    (ht : (numericResult op a b contextual).verdict = .accepted ty) :
    Safe (numericValue op l r) ty := by
  cases ha : intCoverage a <;> cases hb : intCoverage b <;>
    simp [numericResult, result, ha, hb, Coverage.product] at ht
  all_goals first
    | exact (coverage_empty ha l hl).elim
    | exact (coverage_empty hb r hr).elim
    | subst ty; exact numericValue_sound (coverage_all ha hl) (coverage_all hb hr)

theorem mayString_sound {t : Ty} {s : String} (h : HasType (.str s) t) :
    mayString t = true := by
  induction t with
  | union l r il ir =>
    rcases h with h | h
    · simp [mayString, il h]
    · simp [mayString, ir h]
  | str => rfl
  | _ => simp [HasType] at h

theorem mayVector_sound {t : Ty} {items : List Val} (h : HasType (.vector items) t) :
    mayVector t = true := by
  induction t with
  | union l r il ir =>
    rcases h with h | h
    · simp [mayVector, il h]
    · simp [mayVector, ir h]
  | vector => rfl
  | _ => simp [HasType] at h

theorem maySeq_sound {t : Ty} {items : List Val} (h : HasType (.seq items) t) :
    maySeq t = true := by
  induction t with
  | union l r il ir =>
    rcases h with h | h
    · simp [maySeq, il h]
    · simp [maySeq, ir h]
  | seq => rfl
  | _ => simp [HasType] at h

theorem destructMapValue_sound {v : Val} {t : Ty}
    (hv : HasType v t) (hSeq : maySeq t = false) :
    Safe (destructMapValue v) t := by
  cases v with
  | seq items =>
    have hs := maySeq_sound hv
    simp [hs] at hSeq
  | _ => simpa [destructMapValue, Safe] using hv

private theorem numericIdentity_classify {v : Val} {t : Ty} (h : HasType v t) :
    let c := numericIdentityCoverage t
    c ≠ .empty ∧ (c = .all → v.isNumericIdentity = true) ∧
      (c = .none → v.isNumericIdentity = false) := by
  induction t with
  | union l r il ir =>
    rcases h with h | h
    · have hl := il h
      cases cl : numericIdentityCoverage l <;> cases cr : numericIdentityCoverage r <;>
        simp_all [numericIdentityCoverage, Coverage.combine]
    · have hr := ir h
      cases cl : numericIdentityCoverage l <;> cases cr : numericIdentityCoverage r <;>
        simp_all [numericIdentityCoverage, Coverage.combine]
  | _ => cases v <;> simp_all [numericIdentityCoverage, HasType, Val.isNumericIdentity]

private theorem numericIdentityResult_sound {multiply contextual : Bool} {t ty : Ty} {v : Val}
    (hv : HasType v t) (hc : (numericIdentityResult multiply t contextual).verdict = .accepted ty) :
    Safe (numericIdentityValue multiply v) ty := by
  have h := numericIdentity_classify hv
  cases ht : numericIdentityCoverage t <;> simp [numericIdentityResult, ht, result] at hc
  · exact (h.1 ht).elim
  · subst ty
    simpa [numericIdentityValue, h.2.1 ht, Safe] using hv

theorem getOutcome_sound {m k d : Val} {mt kt dt : Ty}
    (hm : HasType m mt) (hk : HasType k kt) (hd : HasType d dt)
    (hIndex : mayIndexString mt kt = false) (hVector : mayIndexVector mt kt = false)
    (hOpen : mayLookupOpenMap mt kt = false) :
    Safe (getOutcome m k d) (getTy mt dt kt) := by
  have h := getTy_sound hm hk hd hOpen
  cases m <;> cases k <;> try exact h
  case str.int64 s i =>
    have hs := mayString_sound hm
    cases hi : intCoverage kt with
    | empty => exact (coverage_empty hi _ hk).elim
    | none => exact (coverage_none hi _ hk).elim
    | all | mixed => simp [mayIndexString, hi, hs] at hIndex
  case vector.int64 items i =>
    have hs := mayVector_sound hm
    cases hi : intCoverage kt with
    | empty => exact (coverage_empty hi _ hk).elim
    | none => exact (coverage_none hi _ hk).elim
    | all | mixed => simp [mayIndexVector, hi, hs] at hVector

theorem insertEntry_sound {key : String} {v rest : Val} {a b : Ty}
    (hv : HasType v a) (hr : HasType rest b) (hs : mapShape b = true) :
    Safe (insertEntry key v rest) (.hmapCons key a b) := by
  have h : ∃ entries, rest = .hmap entries := by
    cases b with
    | hmapNil => exact ⟨[], hr⟩
    | hmapCons =>
      obtain ⟨entries, h, _⟩ := hr
      exact ⟨entries, h⟩
    | _ => simp [mapShape] at hs
  obtain ⟨entries, rfl⟩ := h
  simp only [insertEntry]
  split
  · trivial
  · rename_i h
    have hn : entries.lookup key = none := Option.not_isSome_iff_eq_none.mp h
    refine ⟨_, rfl, ⟨v, by simp [List.lookup], hv⟩, ?_⟩
    have he : eraseKey key ((key, v) :: entries) = eraseKey key entries := by simp [eraseKey]
    rwa [he, eraseKey_of_lookup_none hn]

theorem evalCore_sound {v : Val} (hv : HasType v .int64) : Safe (incValue v) .int64 := by
  obtain ⟨n, rfl⟩ := hv
  simp only [incValue]
  split
  · trivial
  · exact ⟨_, rfl⟩

private theorem run_sound (expr : CoreExpr) {tenv : TEnv} {venv : VEnv} {ty : Ty}
    (hEnv : MatchesEnv venv tenv) (hc : (infer tenv expr).verdict = .accepted ty) :
    Safe (run venv expr) ty := by
  induction expr generalizing tenv venv ty with
  | «at» _ e ih => exact ih hEnv hc
  | unchecked | wrongArity | assumeInputs | contractCall | assumeCall =>
    simp [infer, result] at hc
  | checkArg callee expected arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hs : subtyCoverage a expected <;> simp [hs] at hc
    all_goals subst ty; exact ia hEnv ha
  | destructMap arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hs : maySeq a <;> simp [hs] at hc
    subst ty
    exact safe_bind (ia hEnv ha) fun _ hv _ => destructMapValue_sound hv hs
  | nil | bool | int64 | str | kw | emptyMap =>
    injection hc with eq
    subst ty
    first | rfl | exact ⟨_, rfl⟩
  | emptyVector =>
    injection hc with eq
    subst ty
    exact ⟨[], rfl, by simp⟩
  | var i =>
    cases h : tenv[i]?.join with
    | none => simp [infer, h, result] at hc
    | some t =>
      simp [infer, h, result] at hc
      subst ty
      obtain ⟨v, hv, ht⟩ := hEnv i t h
      simpa only [run, hv, Safe] using ht
  | entry key value rest iv ir =>
    cases ha : (infer tenv value).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hb : (infer tenv rest).verdict <;>
      simp [hb] at hc
    rename_i b
    cases hs : mapShape b <;> simp [hs] at hc
    subst ty
    apply safe_bind (iv hEnv ha)
    intro v hv _
    apply safe_bind (ir hEnv hb)
    intro r hr _
    exact insertEntry_sound hv hr hs
  | vectorCons value rest iv ir =>
    cases ha : (infer tenv value).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hb : (infer tenv rest).verdict <;> simp [hb] at hc
    rename_i b
    cases b <;> simp at hc
    subst ty
    exact safe_bind (iv hEnv ha) fun _ hv _ =>
      safe_bind (ir hEnv hb) fun _ hr _ => consVector_sound hv hr
  | collection op arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hb : collectionTy op a <;> simp [hb] at hc
    subst ty
    exact safe_bind (ia hEnv ha) fun _ hv _ => collectionValue_sound hb hv
  | numeric op left right il ir =>
    cases hl : (infer tenv left).verdict <;> simp [infer, withType, hl, blocked, result] at hc
    cases hr : (infer tenv right).verdict <;> simp [hr] at hc
    exact safe_bind (il hEnv hl) fun _ hv _ =>
      safe_bind (ir hEnv hr) fun _ hw _ => numericResult_sound hv hw hc
  | numericIdentity multiply arg ia =>
    cases ha : (infer tenv arg).verdict <;> simp [infer, withType, ha, blocked, result] at hc
    exact safe_bind (ia hEnv ha) fun _ hv _ => numericIdentityResult_sound hv hc
  | conj coll item il ir =>
    cases hl : (infer tenv coll).verdict <;> simp [infer, withType, hl, blocked, result] at hc
    cases hr : (infer tenv item).verdict <;> simp [hr] at hc
    rename_i a b
    cases ht : conjTy b a <;> simp [ht] at hc
    subst ty
    exact safe_bind (il hEnv hl) fun _ hv _ =>
      safe_bind (ir hEnv hr) fun _ hw _ => conjValue_sound hv hw ht
  | assoc map key value im ik iv =>
    cases hm : (infer tenv map).verdict <;> simp [infer, withType, hm, blocked, result] at hc
    cases hk : (infer tenv key).verdict <;> simp [hk] at hc
    cases hv : (infer tenv value).verdict <;> simp [hv] at hc
    rename_i m k v
    cases k <;> simp at hc
    rename_i k
    cases ht : assocTy k v m <;> simp [ht] at hc
    subst ty
    exact safe_bind (im hEnv hm) fun _ hMap _ =>
      safe_bind (ik hEnv hk) fun key hKey _ =>
        safe_bind (iv hEnv hv) fun _ hVal _ => by
          change key = .kw k at hKey
          subst key
          exact assocValue_sound hMap hVal ht
  | letE binder value body iv ib =>
    cases ha : (infer tenv value).verdict <;> simp [infer, ha, blocked, result] at hc
    rename_i a
    apply safe_bind (iv hEnv ha)
    intro v hv _
    exact ib (hEnv.cons hv) hc
  | seq first rest ia ib =>
    cases ha : (infer tenv first).verdict <;> simp [infer, ha, blocked, result] at hc
    exact safe_bind (ia hEnv ha) (fun _ _ _ => ib hEnv hc)
  | ifE test yes no it iy ino =>
    cases ht : (infer tenv test).verdict <;> simp [infer, ht, blocked, result] at hc
    cases hy : (infer (refineEnv tenv test true) yes).verdict <;> simp [hy] at hc
    cases hn : (infer (refineEnv tenv test false) no).verdict <;> simp [hn] at hc
    subst ty
    apply safe_bind (it hEnv ht)
    intro v _ hv
    cases hTruth : v.truthy
    · have h := ino (refineEnv_sound_false hEnv hv hTruth) hn
      cases hr : run venv no <;> simp only [hr, Safe] at h ⊢
      · rename_i f
        cases f <;> exact h
      · exact (hasType_join ..).mpr (.inr h)
    · have h := iy (refineEnv_sound_true hEnv hv hTruth) hy
      cases hr : run venv yes <;> simp only [hr, Safe] at h ⊢
      · rename_i f
        cases f <;> exact h
      · exact (hasType_join ..).mpr (.inl h)
  | someQ arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    subst ty
    exact safe_bind (ia hEnv ha) (fun _ _ _ => ⟨_, rfl⟩)
  | notE arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    subst ty
    exact safe_bind (ia hEnv ha) (fun _ _ _ => ⟨_, rfl⟩)
  | andE left right il ir =>
    cases hl : (infer tenv left).verdict <;> simp [infer, hl, blocked, result] at hc
    cases hr : (infer (refineEnv tenv left true) right).verdict <;> simp [hr] at hc
    subst ty
    apply safe_bind (il hEnv hl)
    intro a ha hRun
    cases hTruth : a.truthy
    · simp only [Bool.false_eq_true, ite_false, Safe]
      exact (hasType_join ..).mpr (.inr (keepFalsy_sound ha hTruth))
    · have h := ir (refineEnv_sound_true hEnv hRun hTruth) hr
      simp only [ite_true]
      cases hv : run venv right <;> simp only [hv, Safe] at h ⊢
      · rename_i f
        cases f <;> exact h
      · exact (hasType_join ..).mpr (.inl h)
  | orE left right il ir =>
    cases hl : (infer tenv left).verdict <;> simp [infer, hl, blocked, result] at hc
    cases hr : (infer (refineEnv tenv left false) right).verdict <;> simp [hr] at hc
    subst ty
    apply safe_bind (il hEnv hl)
    intro a ha hRun
    cases hTruth : a.truthy
    · have h := ir (refineEnv_sound_false hEnv hRun hTruth) hr
      simp only [Bool.false_eq_true, ite_false]
      cases hv : run venv right <;> simp only [hv, Safe] at h ⊢
      · rename_i f
        cases f <;> exact h
      · exact (hasType_join ..).mpr (.inr h)
    · simp only [ite_true, Safe]
      refine (hasType_join ..).mpr (.inl (keepNil_sound ha ?_))
      cases a <;> simp_all [Val.truthy, Val.isNil]
  | inc arg ia =>
    cases ha : (infer tenv arg).verdict <;>
      simp [infer, withType, ha, blocked, result] at hc
    rename_i a
    cases hCov : intCoverage a <;> simp [hCov] at hc
    · subst ty
      exact safe_bind (ia hEnv ha) (fun v hv _ => (coverage_empty hCov v hv).elim)
    · subst ty
      exact safe_bind (ia hEnv ha) (fun _ hv _ => evalCore_sound (coverage_all hCov hv))
  | get map key fallback im ik id =>
    cases hm : (infer tenv map).verdict <;> simp [infer, withType, hm, blocked, result] at hc
    cases hk : (infer tenv key).verdict <;> simp [hk] at hc
    cases hd : (infer tenv fallback).verdict <;> simp [hd] at hc
    rename_i m k d
    cases hi : mayIndexString m k <;> simp [hi] at hc
    cases hv : mayIndexVector m k <;> simp [hv] at hc
    cases ho : mayLookupOpenMap m k <;> simp [ho] at hc
    subst ty
    exact safe_bind (im hEnv hm) fun _ hmv _ =>
      safe_bind (ik hEnv hk) fun _ hkv _ =>
        safe_bind (id hEnv hd) fun _ hdv _ => getOutcome_sound hmv hkv hdv hi hv ho

def FreeIn (i : Nat) : CoreExpr → Prop
  | .var j => i = j
  | .at _ expr | .someQ expr | .notE expr | .inc expr | .collection _ expr | .numericIdentity _ expr
  | .destructMap expr | .checkArg _ _ expr | .contractCall expr =>
    FreeIn i expr
  | .entry _ l r | .seq l r | .vectorCons l r | .numeric _ l r | .conj l r
  | .andE l r | .orE l r =>
    FreeIn i l ∨ FreeIn i r
  | .letE _ value body | .assumeCall _ _ value _ body => FreeIn i value ∨ FreeIn (i + 1) body
  | .ifE a b c | .get a b c | .assoc a b c => FreeIn i a ∨ FreeIn i b ∨ FreeIn i c
  | _ => False

def MatchesFreeEnv (venv : VEnv) (tenv : TEnv) (expr : CoreExpr) : Prop :=
  ∀ i t, FreeIn i expr → tenv[i]?.join = some t → ∃ v, venv[i]? = some v ∧ HasType v t

private theorem constrain_slot_congr (f : Ty → Ty) (j : Nat) {i : Nat} {l r : TEnv}
    (h : l[i]? = r[i]?) : (constrain l j f)[i]? = (constrain r j f)[i]? := by
  by_cases hij : j = i
  · subst j
    simp [constrain, h]
  · simp [constrain, List.getElem?_modify_ne _ _ hij, h]

private theorem refineAtom_slot_congr (test : CoreExpr) (branch : Bool) {i : Nat}
    {l r : TEnv} (h : l[i]? = r[i]?) :
    (refineAtom l test branch)[i]? = (refineAtom r test branch)[i]? := by
  cases test <;> simp only [refineAtom] <;> try exact h
  all_goals repeat' split
  all_goals first | exact h | exact constrain_slot_congr _ _ h

private theorem refine_slot_congr (test : CoreExpr) (branch : Bool) {i : Nat} {l r : TEnv}
    (h : l[i]? = r[i]?) : (refineEnv l test branch)[i]? = (refineEnv r test branch)[i]? := by
  induction test generalizing l r branch with
  | «at» _ e ih => exact ih branch h
  | notE arg ih => exact ih (!branch) h
  | andE left right il ir =>
    cases branch
    · exact h
    · exact ir true (il true h)
  | orE left right il ir =>
    cases branch
    · exact ir false (il false h)
    · exact h
  | _ => exact refineAtom_slot_congr _ branch h

private theorem infer_congr (expr : CoreExpr) {l r : TEnv}
    (h : ∀ i, FreeIn i expr → l[i]? = r[i]?) : infer l expr = infer r expr := by
  induction expr generalizing l r with
  | «at» span expr ih => simp [infer, ih h]
  | inc arg ih | someQ arg ih | notE arg ih | collection _ arg ih | numericIdentity _ arg ih
  | destructMap arg ih | checkArg _ _ arg ih | contractCall arg ih =>
    simp [infer, ih h]
  | var i => simp [infer, h i rfl]
  | entry k a b ia ib | seq a b ia ib | vectorCons a b ia ib | numeric _ a b ia ib
  | conj a b ia ib =>
    simp [infer, ia (fun i hi => h i (.inl hi)), ib (fun i hi => h i (.inr hi))]
  | get a b c ia ib ic | assoc a b c ia ib ic =>
    simp [infer, ia (fun i hi => h i (.inl hi)), ib (fun i hi => h i (.inr (.inl hi))),
      ic (fun i hi => h i (.inr (.inr hi)))]
  | andE left right il ir =>
    have hr := ir (fun i hi => refine_slot_congr left true (h i (.inr hi)))
    simp [infer, il (fun i hi => h i (.inl hi)), hr]
  | orE left right il ir =>
    have hr := ir (fun i hi => refine_slot_congr left false (h i (.inr hi)))
    simp [infer, il (fun i hi => h i (.inl hi)), hr]
  | ifE test yes no it iy ino =>
    have hy := iy (fun i hi => refine_slot_congr test true (h i (.inr (.inl hi))))
    have hn := ino (fun i hi => refine_slot_congr test false (h i (.inr (.inr hi))))
    simp [infer, it (fun i hi => h i (.inl hi)), hy, hn]
  | letE span value body iv ib =>
    have hv := iv (fun i hi => h i (.inl hi))
    have hb (slot : Option Ty) : infer (slot :: l) body = infer (slot :: r) body :=
      ib fun i hi => by
        cases i with
        | zero => rfl
        | succ i => exact h i (.inr hi)
    simp only [infer, hv, hb]
  | assumeCall clantic callSpan args ret body ia ib =>
    have ha := ia (fun i hi => h i (.inl hi))
    have hb : infer (some ret :: l) body = infer (some ret :: r) body :=
      ib fun i hi => by
        cases i with
        | zero => rfl
        | succ i => exact h i (.inr hi)
    simp only [infer, ha, hb]
  | _ => rfl

private theorem restrict_env {venv : VEnv} {tenv : TEnv} {expr : CoreExpr}
    (h : MatchesFreeEnv venv tenv expr) :
    ∃ restricted, MatchesEnv venv restricted ∧
      ∀ i, FreeIn i expr → restricted[i]? = tenv[i]? := by
  classical
  let restricted := tenv.mapIdx fun i slot => if FreeIn i expr then slot else none
  have heq (i : Nat) (hi : FreeIn i expr) : restricted[i]? = tenv[i]? := by
    simp [restricted, hi]
  refine ⟨restricted, ?_, heq⟩
  intro i t ht
  by_cases hi : FreeIn i expr
  · exact h i t hi (heq i hi ▸ ht)
  · cases hs : tenv[i]? <;> simp [restricted, hi, hs] at ht

private theorem limitVerdict_accepted {original : Verdict} {ty : Ty}
    (h : limitVerdict original = .accepted ty) : original = .accepted ty := by
  cases original with
  | accepted t =>
    simp only [limitVerdict] at h
    split at h
    · exact h
    · contradiction
  | _ => contradiction

private theorem limitVerdict_definite {original : Verdict} {code : String}
    {expected actual : Option Ty} (h : limitVerdict original = .definiteTypeError code expected actual) :
    ∃ e a, original = .definiteTypeError code e a := by
  cases original with
  | definiteTypeError op e a =>
    have hop : op = code := (Verdict.definiteTypeError.inj h).1
    exact ⟨e, a, by rw [hop]⟩
  | accepted t =>
    simp only [limitVerdict] at h
    split at h <;> contradiction
  | _ => contradiction

theorem checkExpr_sound (expr : CoreExpr) {tenv : TEnv} {venv : VEnv} {ty : Ty}
    (hEnv : MatchesFreeEnv venv tenv expr) (hc : checkExpr tenv expr = .accepted ty) :
    ∀ fuel, expr.cost ≤ fuel → Safe (eval fuel venv expr) ty := by
  obtain ⟨restricted, hr, heq⟩ := restrict_env hEnv
  rw [checkExpr, ← infer_congr expr heq] at hc
  intro fuel hFuel
  simpa only [eval, ite_eq_left hFuel] using run_sound expr hr (limitVerdict_accepted hc)

theorem checkContractBody_sound (body : CoreExpr) {inputs : TEnv} {args : VEnv} {ty : Ty}
    (hArgs : MatchesFreeEnv args inputs body)
    (hc : checkExpr inputs body = .accepted ty) :
    ∀ fuel, body.cost ≤ fuel → Safe (eval fuel args body) ty :=
  checkExpr_sound body hArgs hc

private theorem lookup_isSome_of_mem {k : String} {x : β} :
    ∀ {l : List (String × β)}, (k, x) ∈ l → (l.lookup k).isSome
  | (k', y) :: l, h => by
    by_cases hk : k = k'
    · subst hk; simp [List.lookup]
    · rw [lookup_cons_ne hk]
      simp only [List.mem_cons, Prod.mk.injEq, hk, false_and, false_or] at h
      exact lookup_isSome_of_mem h

private theorem mem_of_lookup {k : String} {x : β} :
    ∀ {l : List (String × β)}, l.lookup k = some x → (k, x) ∈ l
  | (k', y) :: l, h => by
    by_cases hk : k = k'
    · subst hk; simp [List.lookup] at h; simp [h]
    · rw [lookup_cons_ne hk] at h
      exact List.mem_cons_of_mem _ (mem_of_lookup h)

def MapField.Admits (field : MapField) (value : Option Val) : Prop :=
  (field.required = true → value.isSome) ∧ ∀ v, value = some v → HasType v field.ty

private theorem consField_sound {key : String} {field : MapField}
    {tail : Option (List (String × MapField) × Bool)} {fields : List (String × MapField)}
    {isOpen : Bool} {entries : List (String × Val)}
    (h : consField key field tail = some (fields, isOpen))
    (hField : field.Admits (entries.lookup key))
    (hTail : ∀ {fs o}, tail = some (fs, o) →
      (∀ k f, (k, f) ∈ fs → f.Admits ((eraseKey key entries).lookup k)) ∧
      (o = false → ∀ k x, (eraseKey key entries).lookup k = some x → (fs.lookup k).isSome)) :
    (∀ k f, (k, f) ∈ fields → f.Admits (entries.lookup k)) ∧
      (isOpen = false → ∀ k x, entries.lookup k = some x → (fields.lookup k).isSome) := by
  cases ht : tail with
  | none => simp [consField, ht] at h
  | some p =>
    obtain ⟨fs, o⟩ := p
    obtain ⟨hmem, hclosed⟩ := hTail ht
    cases hk : (fs.lookup key).isSome with
    | true => simp [consField, ht, hk] at h
    | false =>
      simp only [consField, ht, hk, Bool.false_eq_true, ite_false, Option.some.injEq,
        Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      constructor
      · intro k f hm
        rcases List.mem_cons.mp hm with he | htail
        · cases he
          exact hField
        · have hne : k ≠ key := fun heq => by
            subst heq
            rw [lookup_isSome_of_mem htail] at hk
            contradiction
          rw [← lookup_eraseKey_ne hne]
          exact hmem k f htail
      · intro hOpen k x hx
        by_cases hne : k = key
        · subst hne; simp [List.lookup]
        · rw [lookup_cons_ne hne]
          exact hclosed hOpen k x (by rwa [lookup_eraseKey_ne hne])

theorem mapFields_sound {t : Ty} {fields : List (String × MapField)} {isOpen : Bool} {v : Val}
    (h : mapFields t = some (fields, isOpen)) (hv : HasType v t) :
    ∃ entries, v = .hmap entries ∧
      (∀ k field, (k, field) ∈ fields → field.Admits (entries.lookup k)) ∧
      (isOpen = false → ∀ k x, entries.lookup k = some x → (fields.lookup k).isSome) := by
  induction t generalizing fields isOpen v with
  | hmapNil =>
    simp only [mapFields, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨[], hv, by simp, by simp [List.lookup]⟩
  | hmapOpen =>
    simp only [mapFields, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    obtain ⟨entries, rfl⟩ := hv
    exact ⟨entries, rfl, by simp, by simp⟩
  | hmapCons key field rest _ ir =>
    obtain ⟨entries, rfl, ⟨value, hl, hValue⟩, hRest⟩ := hv
    refine ⟨entries, rfl, consField_sound h ⟨by simp [hl], ?_⟩ fun hr => ?_⟩
    · intro x hx
      rw [hl, Option.some.injEq] at hx
      exact hx ▸ hValue
    · obtain ⟨es, hes, hs⟩ := ir hr hRest
      cases hes
      exact hs
  | hmapOpt key field rest _ ir =>
    obtain ⟨entries, rfl, hValue, hRest⟩ := hv
    refine ⟨entries, rfl, consField_sound h ⟨by simp, hValue⟩ fun hr => ?_⟩
    obtain ⟨es, hes, hs⟩ := ir hr hRest
    cases hes
    exact hs
  | _ => simp [mapFields] at h

/-- `fieldCoverage` rejects a field only with one of these witnesses. -/
private def FieldMismatch (sub : Ty → Ty → Coverage) (af : List (String × MapField))
    (aOpen : Bool) (key : String) (expected : MapField) : Prop :=
  (∃ actual, af.lookup key = some actual ∧
    ((sub actual.ty expected.ty = .none ∧ (actual.required || expected.required) = true) ∨
      (sub actual.ty expected.ty = .empty ∧ expected.required = true))) ∨
  (af.lookup key = none ∧ aOpen = false ∧ expected.required = true)

private theorem fieldCoverage_step {sub : Ty → Ty → Coverage} {af : List (String × MapField)}
    {aOpen : Bool} {acc : Coverage} {k : String} {field : MapField}
    (h : fieldCoverage sub af aOpen acc (k, field) = .none) :
    acc = .none ∨ FieldMismatch sub af aOpen k field := by
  cases hacc : acc with
  | none => exact .inl rfl
  | _ =>
    right
    subst hacc
    simp only [fieldCoverage] at h
    cases hl : af.lookup k with
    | none =>
      cases aOpen <;> cases hr : field.required <;> simp [hl, hr] at h
      exact .inr ⟨hl, rfl, hr⟩
    | some actual =>
      refine .inl ⟨actual, hl, ?_⟩
      cases hs : sub actual.ty field.ty <;> cases ha : actual.required <;>
        cases hr : field.required <;> simp_all

private theorem fieldCoverage_none {sub : Ty → Ty → Coverage} {af : List (String × MapField)}
    {aOpen : Bool} :
    ∀ (ef : List (String × MapField)) (acc : Coverage),
      ef.foldl (fieldCoverage sub af aOpen) acc = .none →
      acc = .none ∨ ∃ k field, (k, field) ∈ ef ∧ FieldMismatch sub af aOpen k field
  | [], _, h => .inl h
  | (k, field) :: ef, _, h => by
    rcases fieldCoverage_none ef _ h with h | ⟨k', f', hm, hw⟩
    · exact (fieldCoverage_step h).imp_right fun hw => ⟨k, field, by simp, hw⟩
    · exact .inr ⟨k', f', List.mem_cons_of_mem _ hm, hw⟩

theorem mapCoverage_sound {sub : Ty → Ty → Coverage}
    (hsub : ∀ {a e : Ty} {x : Val}, HasType x a →
      sub a e ≠ .empty ∧ (sub a e = .none → ¬ HasType x e))
    {a e : Ty} {v : Val} (ha : HasType v a) (he : HasType v e)
    (hA : mapHeaded a = true) (hE : mapHeaded e = true) :
    mapCoverage sub a e ≠ .none := by
  unfold mapCoverage
  cases hfa : mapFields a with
  | none => simp [hA, hE]
  | some pa =>
    cases hfe : mapFields e with
    | none => simp [hA, hE]
    | some pe =>
      obtain ⟨af, aOpen⟩ := pa
      obtain ⟨ef, eOpen⟩ := pe
      obtain ⟨es, rfl, amem, aclosed⟩ := mapFields_sound hfa ha
      obtain ⟨es', hes, emem, eclosed⟩ := mapFields_sound hfe he
      cases hes
      simp only
      split
      · rename_i hreq
        exfalso
        rcases fieldCoverage_none ef _ hreq with h | ⟨k, field, hm, hw⟩
        · cases h
        · obtain ⟨hePresent, heTy⟩ := emem k field hm
          rcases hw with ⟨actual, hl, hw⟩ | ⟨hl, rfl, hr⟩
          · obtain ⟨haPresent, haTy⟩ := amem k actual (mem_of_lookup hl)
            have hx : (es.lookup k).isSome := by
              rcases hw with ⟨_, hr⟩ | ⟨_, hr⟩
              · rcases Bool.or_eq_true_iff.mp hr with hr | hr
                · exact haPresent hr
                · exact hePresent hr
              · exact hePresent hr
            obtain ⟨x, hx⟩ := Option.isSome_iff_exists.mp hx
            obtain ⟨hne, hn⟩ := hsub (e := field.ty) (haTy x hx)
            rcases hw with ⟨hs, _⟩ | ⟨hs, _⟩
            · exact hn hs (heTy x hx)
            · exact hne hs
          · obtain ⟨x, hx⟩ := Option.isSome_iff_exists.mp (hePresent hr)
            have := aclosed rfl k x hx
            rw [hl] at this
            contradiction
      · rename_i reqCheck hreq
        split
        · exact hreq
        · split
          · rename_i hOpen hextra
            obtain ⟨⟨k, field⟩, hm, hr⟩ := List.any_eq_true.mp hextra
            obtain ⟨hm, hk⟩ := List.mem_filter.mp hm
            obtain ⟨x, hx⟩ := Option.isSome_iff_exists.mp ((amem k field hm).1 hr)
            have hs := eclosed (by simpa using hOpen) k x hx
            simp only [Option.isNone_iff_eq_none] at hk
            simp [hk] at hs
          · split
            · simp
            · exact hreq

private theorem fieldCoverage_ne_empty {sub : Ty → Ty → Coverage} {af : List (String × MapField)}
    {aOpen : Bool} : ∀ (ef : List (String × MapField)) (acc : Coverage), acc ≠ .empty →
      ef.foldl (fieldCoverage sub af aOpen) acc ≠ .empty
  | [], _, h => h
  | (k, ety) :: ef, acc, h => by
    apply fieldCoverage_ne_empty ef
    simp only [fieldCoverage]
    split
    · simp
    · repeat' split
      all_goals simp_all

theorem mapCoverage_ne_empty (sub : Ty → Ty → Coverage) (a e : Ty) :
    mapCoverage sub a e ≠ .empty := by
  unfold mapCoverage
  split
  · rename_i af aOpen ef eOpen _ _
    have h := fieldCoverage_ne_empty (sub := sub) (af := af) (aOpen := aOpen) ef .all (by simp)
    generalize List.foldl (fieldCoverage sub af aOpen) Coverage.all ef = r at h ⊢
    cases r <;> simp only <;> repeat' split
    all_goals simp_all
  · split <;> simp

private theorem combine_cases {a b : Coverage} :
    (a.combine b = .empty → a = .empty) ∧
      (a.combine b = .none → (a = .none ∨ a = .empty)) := by
  cases a <;> cases b <;> simp [Coverage.combine]

private theorem combine_comm (a b : Coverage) : a.combine b = b.combine a := by
  cases a <;> cases b <;> rfl

private theorem orElse_cases {a b : Coverage} (h : a.orElse b = .none) :
    (a = .none ∨ a = .empty) ∧ (b = .none ∨ b = .empty) := by
  cases a <;> cases b <;> simp_all [Coverage.orElse]

private theorem orElse_ne_empty {a b : Coverage} (h : a ≠ .empty) : a.orElse b ≠ .empty := by
  cases a <;> cases b <;> simp_all [Coverage.orElse]

theorem subtyCoverageFuel_sound (fuel : Nat) {a e : Ty} {v : Val} (hv : HasType v a) :
    subtyCoverageFuel fuel a e ≠ .empty ∧
      (subtyCoverageFuel fuel a e = .none → ¬ HasType v e) := by
  induction fuel generalizing a e v with
  | zero => simp [subtyCoverageFuel]
  | succ fuel ih =>
    by_cases hen : e = .never
    · subst hen
      cases a with
      | never => exact hv.elim
      | _ => simp [subtyCoverageFuel, HasType]
    cases a with
    | never => exact hv.elim
    | union l r =>
      rw [subtyCoverageFuel.eq_4 _ _ _ _ hen]
      rcases hv with hv | hv
      · obtain ⟨hne, hn⟩ := @ih l e v hv
        have := (combine_cases (a := subtyCoverageFuel fuel l e) (b := subtyCoverageFuel fuel r e))
        refine ⟨fun h => hne (this.1 h), fun h => hn ?_⟩
        rcases this.2 h with h | h
        · exact h
        · exact absurd h hne
      · obtain ⟨hne, hn⟩ := @ih r e v hv
        rw [combine_comm]
        have := (combine_cases (a := subtyCoverageFuel fuel r e) (b := subtyCoverageFuel fuel l e))
        refine ⟨fun h => hne (this.1 h), fun h => hn ?_⟩
        rcases this.2 h with h | h
        · exact h
        · exact absurd h hne
    | _ =>
      cases e
      case never => exact absurd rfl hen
      case union l r =>
        rw [subtyCoverageFuel.eq_5 _ _ _ _ (by simp) (by simp)]
        obtain ⟨hl, hln⟩ := @ih _ l v hv
        obtain ⟨_, hrn⟩ := @ih _ r v hv
        refine ⟨orElse_ne_empty hl, fun h => ?_⟩
        obtain ⟨h1, h2⟩ := orElse_cases h
        simp only [HasType, not_or]
        exact ⟨hln (h1.resolve_right hl), hrn (h2.resolve_right ‹_›)⟩
      all_goals
        simp only [subtyCoverageFuel]
      all_goals
        first
        | (refine ⟨mapCoverage_ne_empty _ _ _, fun h he => mapCoverage_sound
            (fun hx => ih hx) hv he rfl rfl h⟩)
        | (refine ⟨mapCoverage_ne_empty _ _ _, fun _ he => ?_⟩
           clear ih
           cases v <;> simp only [HasType] at hv he <;> simp_all)
        | (split
           · simp
           · rename_i hne
             simp only [HasType] at hv ⊢
             subst hv
             simp_all)
        | (split <;> simp)
        | simp

theorem subtyCoverage_none_sound {a e : Ty} {v : Val} (hv : HasType v a)
    (h : subtyCoverage a e = .none) : ¬ HasType v e :=
  (subtyCoverageFuel_sound 64 hv).2 h

private theorem checkArgError_sound {tenv : TEnv} {venv : VEnv} {callee : String}
    {expected : Ty} {arg : CoreExpr} {v : Val} {code : String} {e a : Option Ty}
    (hEnv : MatchesEnv venv tenv) (hArg : run venv arg = .ok v)
    (hc : (infer tenv (.checkArg callee expected arg)).verdict = .definiteTypeError code e a) :
    ¬ HasType v expected := by
  cases ha : (infer tenv arg).verdict <;> simp [infer, withType, ha, blocked, result] at hc
  rename_i t
  cases hs : subtyCoverage t expected <;> simp [hs] at hc
  have hv := run_sound arg hEnv ha
  rw [hArg, Safe] at hv
  exact subtyCoverage_none_sound hv hs

private theorem incTypeError_sound {tenv : TEnv} {venv : VEnv} {arg : CoreExpr} {v : Val}
    {expected actual : Option Ty}
    (hEnv : MatchesEnv venv tenv) (hArg : run venv arg = .ok v)
    (hc : (infer tenv (.inc arg)).verdict = .definiteTypeError "inc" expected actual)
    (fuel : Nat) (hf : (CoreExpr.inc arg).cost ≤ fuel) :
    eval fuel venv (.inc arg) = .error (.typeError "inc") := by
  cases ha : (infer tenv arg).verdict <;>
    simp [infer, withType, ha, blocked, result] at hc
  rename_i a
  cases hCov : intCoverage a <;> simp [hCov] at hc
  have hv : HasType v a := by
    have h := run_sound arg hEnv ha
    simpa only [hArg, Safe] using h
  rw [eval, ite_eq_left hf, run, hArg]
  cases v <;> try rfl
  case int64 n => exact (coverage_none hCov n hv).elim

/-- What a definite type error at `call` asserts once the call's operands have
evaluated: a primitive operation fails with a modeled type error, and an argument
checked against a Malli parameter contract lies outside the declared type. -/
def DefiniteFailure (fuel : Nat) (venv : VEnv) (call : CoreExpr) : Prop :=
  (∃ operation, eval fuel venv call = .error (.typeError operation)) ∨
  ∃ callee expected arg v, call.bare = .checkArg callee expected arg ∧
    run venv arg = .ok v ∧ ¬ HasType v expected

/-- A type error in a primitive call requires its operands to evaluate first. -/
inductive CallReady (venv : VEnv) : CoreExpr → Prop
  | spanned : CallReady venv call → CallReady venv (.at span call)
  | checkArg : run venv arg = .ok value → CallReady venv (.checkArg callee expected arg)
  | inc : run venv arg = .ok value → CallReady venv (.inc arg)
  | numeric : run venv left = .ok a → run venv right = .ok b →
      CallReady venv (.numeric op left right)
  | numericIdentity : run venv arg = .ok value → CallReady venv (.numericIdentity multiply arg)
  | wrongArity : CallReady venv (.wrongArity op count)

private theorem definiteTypeError_sound_raw {tenv : TEnv} {venv : VEnv} {call : CoreExpr}
    {code : String} {expected actual : Option Ty}
    (hEnv : MatchesEnv venv tenv) (hCall : CallReady venv call)
    (hc : (infer tenv call).verdict = .definiteTypeError code expected actual)
    (fuel : Nat) (hf : call.cost ≤ fuel) : DefiniteFailure fuel venv call := by
  induction hCall with
  | @spanned call span hCall ih =>
    have hSub : call.cost ≤ fuel := by simp [CoreExpr.cost] at hf; omega
    rcases ih (by simpa only [infer, child] using hc) hSub with ⟨op, hop⟩ | ⟨c, e, arg, v, hb, hr, hn⟩
    · exact .inl ⟨op, by simpa only [eval, ite_eq_left hf, ite_eq_left hSub, run] using hop⟩
    · exact .inr ⟨c, e, arg, v, by simpa only [CoreExpr.bare] using hb, hr, hn⟩
  | @checkArg arg value callee expected hArg =>
    exact .inr ⟨callee, expected, arg, value, rfl, hArg, checkArgError_sound hEnv hArg hc⟩
  | @inc arg value hArg =>
    have hCode : code = "inc" := by
      cases ha : (infer tenv arg).verdict <;>
        simp [infer, withType, ha, blocked, result] at hc
      rename_i a
      cases hi : intCoverage a <;> simp [hi] at hc
      exact hc.1.symm
    subst code
    exact .inl ⟨"inc", incTypeError_sound hEnv hArg hc fuel hf⟩
  | @numeric left a right b op hLeft hRight =>
    cases hl : (infer tenv left).verdict <;> simp [infer, withType, hl, blocked, result] at hc
    cases hr : (infer tenv right).verdict <;> simp [hr] at hc
    have hva := run_sound left hEnv hl
    have hvb := run_sound right hEnv hr
    rw [hLeft, Safe] at hva
    rw [hRight, Safe] at hvb
    exact .inl ⟨op.name, by simpa [eval, hf, run, hLeft, hRight, Except.bind] using
      numericResult_definite hva hvb hc⟩
  | @numericIdentity arg value multiply hArg =>
    cases ha : (infer tenv arg).verdict <;> simp [infer, withType, ha, blocked, result] at hc
    rename_i t
    cases ht : numericIdentityCoverage t <;> simp [numericIdentityResult, ht, result] at hc
    have hv := run_sound arg hEnv ha
    rw [hArg, Safe] at hv
    have h := (numericIdentity_classify hv).2.2 ht
    exact .inl ⟨(if multiply then "*" else "+"),
      by simp [eval, hf, run, hArg, Except.bind, numericIdentityValue, h]⟩
  | @wrongArity op count => exact .inl ⟨op, by simp [eval, hf, run]⟩

theorem definiteTypeError_sound {tenv : TEnv} {venv : VEnv} {call : CoreExpr}
    {code : String} {expected actual : Option Ty}
    (hEnv : MatchesFreeEnv venv tenv call) (hCall : CallReady venv call)
    (hc : checkExpr tenv call = .definiteTypeError code expected actual)
    (fuel : Nat) (hf : call.cost ≤ fuel) : DefiniteFailure fuel venv call := by
  obtain ⟨restricted, hr, heq⟩ := restrict_env hEnv
  rw [checkExpr, ← infer_congr call heq] at hc
  obtain ⟨_, _, hRaw⟩ := limitVerdict_definite hc
  exact definiteTypeError_sound_raw hr hCall hRaw fuel hf

/-! ### Definite errors at nested sites

A diagnostic is reported at a subexpression, which the checker checks under the
type environment of its position: a refinement of the enclosing environment
inside `if` branches and the right operands of `and` and `or`, and an extended
environment inside `let` bodies. -/

/-- The slot `infer` binds for a `let` body. -/
def letSlot (tenv : TEnv) (value : CoreExpr) : Option Ty :=
  match (infer tenv value).verdict with
  | .accepted t => some t
  | _ => none

/-- `Operand expr c`: `c` is an immediate subexpression of `expr` that is checked, and evaluated
when reached, in the environments of `expr`. -/
inductive Operand : CoreExpr → CoreExpr → Prop
  | spanned : Operand (.at span e) e
  | checkArg : Operand (.checkArg callee expected arg) arg
  | contractCall : Operand (.contractCall args) args
  | assumeArgs : Operand (.assumeCall clantic span args ret body) args
  | destructMap : Operand (.destructMap arg) arg
  | entryValue : Operand (.entry key value rest) value
  | entryRest : Operand (.entry key value rest) rest
  | vectorValue : Operand (.vectorCons value rest) value
  | vectorRest : Operand (.vectorCons value rest) rest
  | collection : Operand (.collection op arg) arg
  | numericLeft : Operand (.numeric op left right) left
  | numericRight : Operand (.numeric op left right) right
  | numericIdentity : Operand (.numericIdentity multiply arg) arg
  | conjColl : Operand (.conj coll item) coll
  | conjItem : Operand (.conj coll item) item
  | assocMap : Operand (.assoc map key value) map
  | assocKey : Operand (.assoc map key value) key
  | assocValue : Operand (.assoc map key value) value
  | letValue : Operand (.letE binder value body) value
  | seqFirst : Operand (.seq first rest) first
  | seqRest : Operand (.seq first rest) rest
  | ifTest : Operand (.ifE test yes no) test
  | someQ : Operand (.someQ arg) arg
  | notE : Operand (.notE arg) arg
  | andLeft : Operand (.andE left right) left
  | orLeft : Operand (.orE left right) left
  | inc : Operand (.inc arg) arg
  | getMap : Operand (.get map key fallback) map
  | getKey : Operand (.get map key fallback) key
  | getFallback : Operand (.get map key fallback) fallback

/-- `Site tenv expr tenv' sub`: the checker checks the subexpression `sub` of `expr`
under `tenv'` when it checks `expr` under `tenv`. -/
inductive Site : TEnv → CoreExpr → TEnv → CoreExpr → Prop
  | refl : Site tenv expr tenv expr
  | operand : Operand expr c → Site tenv c tenv' sub → Site tenv expr tenv' sub
  | ifYes : Site (refineEnv tenv test true) yes tenv' sub → Site tenv (.ifE test yes no) tenv' sub
  | ifNo : Site (refineEnv tenv test false) no tenv' sub → Site tenv (.ifE test yes no) tenv' sub
  | andRight : Site (refineEnv tenv left true) right tenv' sub →
      Site tenv (.andE left right) tenv' sub
  | orRight : Site (refineEnv tenv left false) right tenv' sub →
      Site tenv (.orE left right) tenv' sub
  | letBody : Site (letSlot tenv value :: tenv) body tenv' sub →
      Site tenv (.letE binder value body) tenv' sub
  | assumeBody : Site (some ret :: tenv) body tenv' sub →
      Site tenv (.assumeCall clantic span args ret body) tenv' sub
  | inputs : Site inputs body tenv' sub → Site tenv (.assumeInputs inputs body) tenv' sub

/-- `Reach venv tenv expr venv' tenv' sub`: evaluating `expr` in `venv` evaluates
the site `sub` in `venv'`, and the checker checks `sub` under `tenv'`. An `if`
branch is entered for the test outcome that selects it, the right operand of `and`
after a truthy left operand, the right operand of `or` after a falsy left operand,
and a `let` body with the bound value. External contract positions are entered
under the contract's assumptions (the call returns a value of the assumed type,
the arguments match the declared inputs). -/
inductive Reach : VEnv → TEnv → CoreExpr → VEnv → TEnv → CoreExpr → Prop
  | refl : Reach venv tenv expr venv tenv expr
  | operand : Operand expr c → Reach venv tenv c venv' tenv' sub →
      Reach venv tenv expr venv' tenv' sub
  | ifYes : run venv test = .ok v → v.truthy = true →
      Reach venv (refineEnv tenv test true) yes venv' tenv' sub →
      Reach venv tenv (.ifE test yes no) venv' tenv' sub
  | ifNo : run venv test = .ok v → v.truthy = false →
      Reach venv (refineEnv tenv test false) no venv' tenv' sub →
      Reach venv tenv (.ifE test yes no) venv' tenv' sub
  | andRight : run venv left = .ok v → v.truthy = true →
      Reach venv (refineEnv tenv left true) right venv' tenv' sub →
      Reach venv tenv (.andE left right) venv' tenv' sub
  | orRight : run venv left = .ok v → v.truthy = false →
      Reach venv (refineEnv tenv left false) right venv' tenv' sub →
      Reach venv tenv (.orE left right) venv' tenv' sub
  | letBody : run venv value = .ok v →
      Reach (v :: venv) (letSlot tenv value :: tenv) body venv' tenv' sub →
      Reach venv tenv (.letE binder value body) venv' tenv' sub
  | assumeBody : HasType r ret →
      Reach (r :: venv) (some ret :: tenv) body venv' tenv' sub →
      Reach venv tenv (.assumeCall clantic span args ret body) venv' tenv' sub
  | inputs : MatchesEnv args inputs → Reach args inputs body venv' tenv' sub →
      Reach venv tenv (.assumeInputs inputs body) venv' tenv' sub

theorem Reach.site {venv venv' : VEnv} {tenv tenv' : TEnv} {expr sub : CoreExpr}
    (h : Reach venv tenv expr venv' tenv' sub) : Site tenv expr tenv' sub := by
  induction h with
  | refl => exact .refl
  | operand ho _ ih => exact .operand ho ih
  | ifYes _ _ _ ih => exact .ifYes ih
  | ifNo _ _ _ ih => exact .ifNo ih
  | andRight _ _ _ ih => exact .andRight ih
  | orRight _ _ _ ih => exact .orRight ih
  | letBody _ _ ih => exact .letBody ih
  | assumeBody _ _ ih => exact .assumeBody ih
  | inputs _ _ ih => exact .inputs ih

theorem MatchesEnv.consNone {venv : VEnv} {tenv : TEnv} (hEnv : MatchesEnv venv tenv)
    (v : Val) : MatchesEnv (v :: venv) (none :: tenv) := by
  intro i t hi
  cases i with
  | zero => simp at hi
  | succ i => exact hEnv i t hi

theorem letSlot_matches {venv : VEnv} {tenv : TEnv} {value : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv value = .ok v) :
    MatchesEnv (v :: venv) (letSlot tenv value :: tenv) := by
  cases hv : (infer tenv value).verdict with
  | accepted t =>
    have hs := run_sound value hEnv hv
    rw [hRun, Safe] at hs
    simpa only [letSlot, hv] using hEnv.cons hs
  | _ => simpa only [letSlot, hv] using hEnv.consNone v

/-- Every reached site is evaluated in a runtime environment that satisfies the
type environment it is checked under. -/
theorem Reach.matches {venv venv' : VEnv} {tenv tenv' : TEnv} {expr sub : CoreExpr}
    (h : Reach venv tenv expr venv' tenv' sub) (hEnv : MatchesEnv venv tenv) :
    MatchesEnv venv' tenv' := by
  induction h with
  | refl => exact hEnv
  | operand _ _ ih => exact ih hEnv
  | ifYes hRun hTruth _ ih => exact ih (refineEnv_sound_true hEnv hRun hTruth)
  | ifNo hRun hTruth _ ih => exact ih (refineEnv_sound_false hEnv hRun hTruth)
  | andRight hRun hTruth _ ih => exact ih (refineEnv_sound_true hEnv hRun hTruth)
  | orRight hRun hTruth _ ih => exact ih (refineEnv_sound_false hEnv hRun hTruth)
  | letBody hRun _ ih => exact ih (letSlot_matches hEnv hRun)
  | assumeBody hr _ ih => exact ih (hEnv.cons hr)
  | inputs hArgs _ ih => exact ih hArgs

/-- A definite type error at a reached site is a definite failure there. -/
theorem definiteSite_sound {venv venv' : VEnv} {tenv tenv' : TEnv} {expr call : CoreExpr}
    {code : String} {expected actual : Option Ty}
    (hEnv : MatchesEnv venv tenv) (hReach : Reach venv tenv expr venv' tenv' call)
    (hCall : CallReady venv' call)
    (hc : (infer tenv' call).verdict = .definiteTypeError code expected actual)
    (fuel : Nat) (hf : call.cost ≤ fuel) : DefiniteFailure fuel venv' call :=
  definiteTypeError_sound_raw (hReach.matches hEnv) hCall hc fuel hf

/-- Primitive calls are the only expressions that report a definite type error of
their own. -/
def CoreExpr.primitiveCall : CoreExpr → Bool
  | .inc _ | .numeric .. | .numericIdentity .. | .checkArg .. | .wrongArity .. => true
  | _ => false

private theorem withType_diagnostic {a : Inference} {g : Ty → Inference}
    (h : (withType a g).diagnostic = true) :
    ∃ t, a.verdict = .accepted t ∧ (g t).diagnostic = true ∧
      (withType a g).verdict = (g t).verdict := by
  unfold withType at h ⊢
  split at h
  · rename_i t ht
    exact ⟨t, ht, h, rfl⟩
  · simp [result] at h

private theorem withType_findings {a : Inference} {g : Ty → Inference} {f : Finding}
    (h : f ∈ (withType a g).findings) :
    f ∈ a.findings ∨ ∃ t, f ∈ (g t).findings := by
  unfold withType at h
  split at h
  · simp only [List.mem_append] at h
    rcases h with h | h
    · exact .inl h
    · exact .inr ⟨_, h⟩
  · exact .inl (by simpa [result] using h)

private theorem diagnostic_site {tenv : TEnv} {expr : CoreExpr} {code : String}
    {expected actual : Option Ty}
    (hd : (infer tenv expr).diagnostic = true)
    (hv : (infer tenv expr).verdict = .definiteTypeError code expected actual) :
    ∃ tenv' call, Site tenv expr tenv' call ∧ call.primitiveCall = true ∧
      (infer tenv' call).verdict = (infer tenv expr).verdict := by
  induction expr generalizing tenv with
  | inc | numeric | numericIdentity | checkArg | wrongArity =>
    exact ⟨tenv, _, .refl, rfl, rfl⟩
  | letE binder value body _ ib =>
    cases ha : (infer tenv value).verdict <;> simp [infer, ha, result, blocked] at hd hv ⊢
    rename_i t
    obtain ⟨tenv', call, hs, hp, he⟩ := ib hd hv
    exact ⟨tenv', call, .letBody (by simpa only [letSlot, ha] using hs), hp, he⟩
  | seq first rest _ ir =>
    cases ha : (infer tenv first).verdict <;> simp [infer, ha, result, blocked] at hd hv ⊢
    obtain ⟨tenv', call, hs, hp, he⟩ := ir hd hv
    exact ⟨tenv', call, .operand .seqRest hs, hp, he⟩
  | destructMap | collection | someQ | notE =>
    exfalso
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hd
    first | (split at hg <;> simp [result] at hg) | simp [result] at hg
  | entry =>
    exfalso
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hd
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hg
    split at hg <;> simp [result] at hg
  | vectorCons | conj =>
    exfalso
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hd
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hg
    split at hg <;> simp [result] at hg
  | assoc | get =>
    exfalso
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hd
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hg
    obtain ⟨_, _, hg, _⟩ := withType_diagnostic hg
    repeat' split at hg
    all_goals simp [result] at hg
  | var i =>
    exfalso
    simp only [infer] at hd
    split at hd <;> simp [result] at hd
  | _ =>
    exfalso
    simp [infer, child, result] at hd

/-- Every finding reported as a definite type error comes from a primitive call
at a site of the checked expression. -/
theorem definiteFinding_site {tenv : TEnv} {expr : CoreExpr} {f : Finding} {code : String}
    {expected actual : Option Ty}
    (hf : f ∈ (infer tenv expr).findings) (hd : f.diagnostic = true)
    (hv : f.verdict = .definiteTypeError code expected actual) :
    ∃ tenv' call, Site tenv expr tenv' call ∧ call.primitiveCall = true ∧
      (infer tenv' call).verdict = f.verdict := by
  induction expr generalizing tenv f with
  | «at» span e ih =>
    simp only [infer, child, List.mem_cons] at hf
    rcases hf with rfl | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := diagnostic_site hd hv
      exact ⟨tenv', call, .operand .spanned hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .spanned hs, hp, he⟩
  | assumeInputs inputs body ih =>
    simp only [infer, List.mem_map] at hf
    obtain ⟨g, hg, rfl⟩ := hf
    obtain ⟨tenv', call, hs, hp, he⟩ := ih (tenv := inputs) hg (by simpa [Finding.markContract] using hd) (by simpa [Finding.markContract] using hv)
    exact ⟨tenv', call, .inputs hs, hp, he⟩
  | contractCall args ih =>
    simp only [infer, List.mem_map] at hf
    obtain ⟨g, hg, rfl⟩ := hf
    obtain ⟨tenv', call, hs, hp, he⟩ := ih hg (by simpa [Finding.markContract] using hd) (by simpa [Finding.markContract] using hv)
    exact ⟨tenv', call, .operand .contractCall hs, hp, he⟩
  | assumeCall clantic span args ret body ia ib =>
    simp only [infer, List.mem_append, List.mem_map, List.mem_cons] at hf
    rcases hf with ⟨g, hg, rfl⟩ | rfl | ⟨g, hg, rfl⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ia hg
        (by cases clantic <;> exact hd) (by cases clantic <;> exact hv)
      exact ⟨tenv', call, .operand .assumeArgs hs, hp, by cases clantic <;> exact he⟩
    · simp at hd
    · obtain ⟨tenv', call, hs, hp, he⟩ := ib hg
        (by cases clantic <;> exact hd) (by cases clantic <;> exact hv)
      exact ⟨tenv', call, .assumeBody hs, hp, by cases clantic <;> exact he⟩
  | checkArg callee expected' arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .checkArg hs, hp, he⟩
    · split at hf <;> simp [result] at hf
  | destructMap arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .destructMap hs, hp, he⟩
    · split at hf <;> simp [result] at hf
  | collection op arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .collection hs, hp, he⟩
    · split at hf <;> simp [result] at hf
  | numericIdentity multiply arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .numericIdentity hs, hp, he⟩
    · simp only [numericIdentityResult] at hf
      split at hf <;> simp [result] at hf
  | someQ arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .someQ hs, hp, he⟩
    · simp [result] at hf
  | notE arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .notE hs, hp, he⟩
    · simp [result] at hf
  | inc arg ih =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ih hf hd hv
      exact ⟨tenv', call, .operand .inc hs, hp, he⟩
    · simp [result] at hf
  | entry key value rest iv ir =>
    rcases withType_findings hf with hf | ⟨_, hf⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := iv hf hd hv
      exact ⟨tenv', call, .operand .entryValue hs, hp, he⟩
    · rcases withType_findings hf with hf | ⟨_, hf⟩
      · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
        exact ⟨tenv', call, .operand .entryRest hs, hp, he⟩
      · split at hf <;> simp [result] at hf
  | vectorCons value rest iv ir =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := iv hf hd hv
      exact ⟨tenv', call, .operand .vectorValue hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
      exact ⟨tenv', call, .operand .vectorRest hs, hp, he⟩
  | numeric op left right il ir =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := il hf hd hv
      exact ⟨tenv', call, .operand .numericLeft hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
      exact ⟨tenv', call, .operand .numericRight hs, hp, he⟩
  | conj coll item il ir =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := il hf hd hv
      exact ⟨tenv', call, .operand .conjColl hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
      exact ⟨tenv', call, .operand .conjItem hs, hp, he⟩
  | assoc map key value im ik iv =>
    simp only [infer, List.mem_append] at hf
    rcases hf with (hf | hf) | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := im hf hd hv
      exact ⟨tenv', call, .operand .assocMap hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ik hf hd hv
      exact ⟨tenv', call, .operand .assocKey hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := iv hf hd hv
      exact ⟨tenv', call, .operand .assocValue hs, hp, he⟩
  | get map key fallback im ik id =>
    simp only [infer, List.mem_append] at hf
    rcases hf with (hf | hf) | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := im hf hd hv
      exact ⟨tenv', call, .operand .getMap hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ik hf hd hv
      exact ⟨tenv', call, .operand .getKey hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := id hf hd hv
      exact ⟨tenv', call, .operand .getFallback hs, hp, he⟩
  | letE binder value body iv ib =>
    simp only [infer, List.mem_append, List.mem_cons] at hf
    rcases hf with hf | rfl | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := iv hf hd hv
      exact ⟨tenv', call, .operand .letValue hs, hp, he⟩
    · simp at hd
    · obtain ⟨tenv', call, hs, hp, he⟩ := ib hf hd hv
      exact ⟨tenv', call, .letBody hs, hp, he⟩
  | seq first rest i1 i2 =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := i1 hf hd hv
      exact ⟨tenv', call, .operand .seqFirst hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := i2 hf hd hv
      exact ⟨tenv', call, .operand .seqRest hs, hp, he⟩
  | ifE test yes no it iy ino =>
    simp only [infer, List.mem_append] at hf
    rcases hf with (hf | hf) | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := it hf hd hv
      exact ⟨tenv', call, .operand .ifTest hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := iy hf hd hv
      exact ⟨tenv', call, .ifYes hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ino hf hd hv
      exact ⟨tenv', call, .ifNo hs, hp, he⟩
  | andE left right il ir =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := il hf hd hv
      exact ⟨tenv', call, .operand .andLeft hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
      exact ⟨tenv', call, .andRight hs, hp, he⟩
  | orE left right il ir =>
    simp only [infer, List.mem_append] at hf
    rcases hf with hf | hf
    · obtain ⟨tenv', call, hs, hp, he⟩ := il hf hd hv
      exact ⟨tenv', call, .operand .orLeft hs, hp, he⟩
    · obtain ⟨tenv', call, hs, hp, he⟩ := ir hf hd hv
      exact ⟨tenv', call, .orRight hs, hp, he⟩
  | var i =>
    simp only [infer] at hf
    split at hf <;> simp [result] at hf
  | _ => simp [infer, result] at hf

/-- Soundness of definite diagnostics: every finding the checker reports as a
definite type error has a site, checked under a possibly refined environment,
such that every evaluation reaching that site with its operands evaluated fails
definitely there. -/
theorem definiteFinding_sound {tenv : TEnv} {expr : CoreExpr} {f : Finding} {code : String}
    {expected actual : Option Ty}
    (hf : f ∈ (infer tenv expr).findings) (hd : f.diagnostic = true)
    (hv : f.verdict = .definiteTypeError code expected actual) :
    ∃ tenv' call, Site tenv expr tenv' call ∧ call.primitiveCall = true ∧
      ∀ venv venv' fuel, MatchesEnv venv tenv → Reach venv tenv expr venv' tenv' call →
        CallReady venv' call → call.cost ≤ fuel → DefiniteFailure fuel venv' call := by
  obtain ⟨tenv', call, hs, hp, he⟩ := definiteFinding_site hf hd hv
  exact ⟨tenv', call, hs, hp, fun _ _ fuel hEnv hReach hCall hFuel =>
    definiteSite_sound hEnv hReach hCall (he.trans hv) fuel hFuel⟩

/-- The findings `checkModule` hands to Rust: each top-level form is checked in the
empty environment, so every definite diagnostic is justified by
`definiteFinding_sound`. -/
theorem checkModule_definite_sound {exprs : List CoreExpr} {verdict : Verdict}
    {findings : List Finding} {f : Finding} {code : String} {expected actual : Option Ty}
    (hm : (verdict, findings) ∈ checkModule exprs) (hf : f ∈ findings)
    (hd : f.diagnostic = true) (hv : f.verdict = .definiteTypeError code expected actual) :
    ∃ expr ∈ exprs, ∃ tenv' call, Site [] expr tenv' call ∧ call.primitiveCall = true ∧
      ∀ venv' fuel, Reach [] [] expr venv' tenv' call →
        CallReady venv' call → call.cost ≤ fuel → DefiniteFailure fuel venv' call := by
  simp only [checkModule, List.mem_map, Prod.mk.injEq] at hm
  obtain ⟨expr, hexpr, -, rfl⟩ := hm
  obtain ⟨g, hg, rfl⟩ := List.mem_map.mp hf
  obtain ⟨c, e, hraw⟩ := limitVerdict_definite hv
  obtain ⟨tenv', call, hs, hp, h⟩ := definiteFinding_sound hg hd hraw
  exact ⟨expr, hexpr, tenv', call, hs, hp, fun venv' fuel hReach hCall hFuel =>
    h [] venv' fuel (fun i t hi => by simp at hi) hReach hCall hFuel⟩

theorem hoverAt_isSome_iff (findings : List Finding) (cursor : UInt64) :
    (hoverAt findings cursor).isSome =
      findings.any (fun g => g.span.contains cursor) := by
  apply Bool.eq_iff_iff.mpr
  rw [List.any_eq_true]
  constructor
  · intro h
    cases hf : hoverAt findings cursor with
    | none => simp [hf] at h
    | some f =>
      obtain ⟨mem, hit⟩ := hoverAt_agrees_with_findings hf
      exact ⟨f, mem, hit⟩
  · rintro ⟨g, hmem, hcont⟩
    induction findings with
    | nil => cases hmem
    | cons head rest ih =>
      rw [hoverAt_cons]
      rcases List.mem_cons.mp hmem with rfl | hrest
      · simp [hcont]
        cases hoverAt rest cursor with
        | none => simp
        | some best => simp; split <;> simp
      · have ih' := ih hrest
        by_cases contains : head.span.contains cursor = true
        · simp [contains]
          cases hfound : hoverAt rest cursor with
          | none => simp [hfound] at ih'
          | some best => simp; split <;> simp
        · simp [contains, ih']

theorem hoverAt_spanWidth_le {findings : List Finding} {cursor : UInt64} {f g : Finding}
    (h : hoverAt findings cursor = some f)
    (hmem : g ∈ findings) (hcont : g.span.contains cursor = true) :
    spanWidth f ≤ spanWidth g := by
  induction findings generalizing f with
  | nil => simp [hoverAt_nil] at h
  | cons head rest ih =>
    rw [hoverAt_cons] at h
    rcases List.mem_cons.mp hmem with rfl | hrest
    · simp only [hcont, ite_true] at h
      cases found : hoverAt rest cursor with
      | none => simp [found] at h; subst f; exact UInt64.le_refl _
      | some best =>
        by_cases hw : spanWidth g ≤ spanWidth best
        · simp [found, hw] at h; subst f; exact UInt64.le_refl _
        · simp [found, hw] at h; subst f
          exact UInt64.le_of_lt (Nat.lt_of_not_le hw)
    · by_cases contains : head.span.contains cursor = true
      · simp only [contains, ite_true] at h
        cases found : hoverAt rest cursor with
        | none =>
          have his : (hoverAt rest cursor).isSome = true := by
            rw [hoverAt_isSome_iff, List.any_eq_true]
            exact ⟨g, hrest, hcont⟩
          simp [found] at his
        | some best =>
          have hbest : spanWidth best ≤ spanWidth g := ih found hrest
          by_cases hw : spanWidth head ≤ spanWidth best
          · simp [found, hw] at h; subst f; exact Nat.le_trans hw hbest
          · simp [found, hw] at h; subst f; exact hbest
      · simp [contains] at h
        exact ih h hrest

theorem hoverAt_minimal (findings : List Finding) (cursor : UInt64) :
    findings.all (fun g =>
      !g.span.contains cursor ||
        match hoverAt findings cursor with
        | none => false
        | some f => decide (spanWidth f ≤ spanWidth g)) = true := by
  rw [List.all_eq_true]
  intro g hmem
  by_cases hcont : g.span.contains cursor = true
  · cases hf : hoverAt findings cursor with
    | none =>
      have his : (hoverAt findings cursor).isSome = true := by
        rw [hoverAt_isSome_iff, List.any_eq_true]
        exact ⟨g, hmem, hcont⟩
      simp [hf] at his
    | some f =>
      have hle := hoverAt_spanWidth_le hf hmem hcont
      simp [hcont, hle]
  · simp [hcont]

theorem hoverAt_same_span_prefers_first (f g : Finding) (cursor : UInt64) :
    hoverAt [f, { g with span := f.span }] cursor =
      if f.span.contains cursor then some f else none := by
  by_cases h : f.span.contains cursor = true
  · simp [hoverAt_cons, hoverAt_nil, spanWidth, h]
  · simp [hoverAt_cons, hoverAt_nil, h]

def outcomeSafe : Outcome → Bool
  | .ok _ | .error (.runtimeError _) => true
  | _ => false

def verdictAcceptedSafe (v : Verdict) (o : Outcome) : Bool :=
  match v with
  | .accepted _ => outcomeSafe o
  | _ => true

theorem infer_accepted_safe (expr : CoreExpr) :
    verdictAcceptedSafe (infer [] expr).verdict (run [] expr) = true := by
  unfold verdictAcceptedSafe
  cases h : (infer [] expr).verdict with
  | accepted ty =>
    have hs := run_sound expr (venv := []) (tenv := []) (fun i t hi => by simp at hi) h
    cases ho : run [] expr with
    | ok _ => rfl
    | error err =>
      rw [ho] at hs
      cases err <;> first | rfl | exact False.elim hs
  | _ => rfl

theorem checkExpr_accepted_safe (expr : CoreExpr) :
    verdictAcceptedSafe (checkExpr [] expr) (run [] expr) = true := by
  unfold verdictAcceptedSafe
  cases hc : checkExpr [] expr with
  | accepted ty =>
    have hi : (infer [] expr).verdict = .accepted ty := limitVerdict_accepted hc
    have hs := infer_accepted_safe expr
    simpa [verdictAcceptedSafe, hi] using hs
  | _ => rfl

end Cljsound
