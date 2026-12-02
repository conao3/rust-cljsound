import Cljsound.Api
import Cljsound.Semantics

namespace Cljsound

def HasType (v : Val) : Ty → Prop
  | .never => False
  | .nil => v = .nil
  | .bool => ∃ b, v = .bool b
  | .int64 => ∃ i, v = .int64 i
  | .str => ∃ s, v = .str s
  | .kw => ∃ k, v = .kw k
  | .kwLit k => v = .kw k
  | .hmapNil => v = .hmap []
  | .hmapCons key field rest => ∃ value entries,
    v = .hmap ((key, value) :: entries) ∧ HasType value field ∧
    HasType (.hmap entries) rest
  | .union l r => HasType v l ∨ HasType v r

@[simp] theorem hasType_join (v : Val) (l r : Ty) :
    HasType v (join l r) ↔ HasType v l ∨ HasType v r := by
  unfold join
  split
  · rename_i h
    simp [h, HasType]
  · split
    · rename_i h
      rcases h with h | h <;> simp [h, HasType]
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
    (hv : HasType v t) (hd : HasType d dt) :
    HasType (getValue v (.kw k) d) (lookupTy k dt t) := by
  induction t generalizing v with
  | never => contradiction
  | union l r il ir =>
    simpa [lookupTy] using
      (show HasType (getValue v (.kw k) d) (lookupTy k dt l) ∨
          HasType (getValue v (.kw k) d) (lookupTy k dt r) from
        hv.elim (fun h => .inl (il h)) (fun h => .inr (ir h)))
  | hmapCons key field rest _ ih =>
    obtain ⟨value, entries, rfl, hValue, hRest⟩ := hv
    by_cases h : k = key
    · simp [lookupTy, getValue, List.lookup, h, hValue]
    · have he : (k == key) = false := beq_eq_false_iff_ne.mpr h
      simpa [lookupTy, getValue, List.lookup, he] using ih hRest
  | _ => cases v <;> simp_all [lookupTy, getValue, HasType]

theorem anyKeyTy_sound {v d : Val} {t dt : Ty} (k : String)
    (hv : HasType v t) (hd : HasType d dt) :
    HasType (getValue v (.kw k) d) (anyKeyTy dt t) := by
  induction t generalizing v with
  | never => contradiction
  | union l r il ir =>
    simpa [anyKeyTy] using
      (show HasType (getValue v (.kw k) d) (anyKeyTy dt l) ∨
          HasType (getValue v (.kw k) d) (anyKeyTy dt r) from
        hv.elim (fun h => .inl (il h)) (fun h => .inr (ir h)))
  | hmapCons key field rest _ ih =>
    obtain ⟨value, entries, rfl, hValue, hRest⟩ := hv
    by_cases h : k = key
    · simp [anyKeyTy, getValue, List.lookup, h, hValue]
    · have he : (k == key) = false := beq_eq_false_iff_ne.mpr h
      simpa [anyKeyTy, getValue, List.lookup, he] using
        Or.inr (a := HasType (getValue (.hmap entries) (.kw k) d) field) (ih hRest)
  | _ => cases v <;> simp_all [anyKeyTy, getValue, HasType]

theorem getTy_sound {v k d : Val} {t kt dt : Ty}
    (hv : HasType v t) (hk : HasType k kt) (hd : HasType d dt) :
    HasType (getValue v k d) (getTy t dt kt) := by
  induction kt with
  | never => contradiction
  | union l r il ir =>
    simpa [getTy] using
      (show HasType (getValue v k d) (getTy t dt l) ∨
          HasType (getValue v k d) (getTy t dt r) from
        hk.elim (fun h => .inl (il h)) (fun h => .inr (ir h)))
  | kw =>
    obtain ⟨key, rfl⟩ := hk
    exact anyKeyTy_sound key hv hd
  | kwLit key =>
    change k = .kw key at hk
    subst k
    exact lookupTy_sound key hv hd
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
  | union l r il ir =>
    simpa [refineLookup] using
      (show HasType v (refineLookup key onlyNil l) ∨
          HasType v (refineLookup key onlyNil r) from
        hv.elim (fun h => .inl (il h htest)) (fun h => .inr (ir h htest)))
  | hmapCons k field rest _ ih =>
    obtain ⟨value, entries, rfl, hValue, hRest⟩ := hv
    by_cases eq : key = k
    · have h := keepNil_sound hValue (by simpa [getValue, List.lookup, eq] using htest)
      have ne : keepNil onlyNil field ≠ .never := fun he => by simp [he, HasType] at h
      simpa only [refineLookup, eq, beq_self_eq_true, ite_true, ne, ite_false] using
        (show HasType (.hmap ((k, value) :: entries)) (.hmapCons k (keepNil onlyNil field) rest)
          from ⟨value, entries, rfl, h, hRest⟩)
    · have he : (key == k) = false := beq_eq_false_iff_ne.mpr eq
      have h := ih hRest (by simpa [getValue, List.lookup, he] using htest)
      have ne : refineLookup key onlyNil rest ≠ .never := fun he => by simp [he, HasType] at h
      simpa only [refineLookup, he, Bool.false_eq_true, ite_false, ne] using
        (show HasType (.hmap ((k, value) :: entries)) (.hmapCons k field (refineLookup key onlyNil rest))
          from ⟨value, entries, rfl, hValue, h⟩)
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

theorem refineEnv_sound {venv : VEnv} {tenv : TEnv} {test : CoreExpr} {v : Val}
    (hEnv : MatchesEnv venv tenv) (hRun : run venv test = .ok v) :
    MatchesEnv venv (refineEnv tenv test v.truthy) := by
  rw [← run_bare venv test] at hRun
  cases ht : test.bare <;> simp only [refineEnv, ht] <;> try exact hEnv
  case var i =>
    cases hv : venv[i]? with
    | none => simp [ht, run, hv] at hRun
    | some value =>
      simp [ht, run, hv] at hRun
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
    simp only [ht, run] at hRun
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

theorem mayString_sound {t : Ty} {s : String} (h : HasType (.str s) t) :
    mayString t = true := by
  induction t with
  | union l r il ir =>
    rcases h with h | h
    · simp [mayString, il h]
    · simp [mayString, ir h]
  | str => rfl
  | _ => simp [HasType] at h

theorem getOutcome_sound {m k d : Val} {mt kt dt : Ty}
    (hm : HasType m mt) (hk : HasType k kt) (hd : HasType d dt)
    (hIndex : mayIndexString mt kt = false) :
    Safe (getOutcome m k d) (getTy mt dt kt) := by
  have h := getTy_sound hm hk hd
  cases m <;> cases k <;> try exact h
  case str.int64 s i =>
    have hs := mayString_sound hm
    cases hi : intCoverage kt with
    | empty => exact (coverage_empty hi _ hk).elim
    | none => exact (coverage_none hi _ hk).elim
    | all | mixed => simp [mayIndexString, hi, hs] at hIndex

theorem insertEntry_sound {key : String} {v rest : Val} {a b : Ty}
    (hv : HasType v a) (hr : HasType rest b) (hs : mapShape b = true) :
    Safe (insertEntry key v rest) (.hmapCons key a b) := by
  have h : ∃ entries, rest = .hmap entries := by
    cases b with
    | hmapNil => exact ⟨[], hr⟩
    | hmapCons =>
      obtain ⟨value, entries, h, _⟩ := hr
      exact ⟨_ :: entries, h⟩
    | _ => simp [mapShape] at hs
  obtain ⟨entries, rfl⟩ := h
  simp only [insertEntry]
  split
  · trivial
  · exact ⟨v, entries, rfl, hv, hr⟩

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
  | unchecked | wrongArity => simp [infer, result] at hc
  | nil | bool | int64 | str | kw | emptyMap =>
    injection hc with eq
    subst ty
    first | rfl | exact ⟨_, rfl⟩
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
    subst ty
    exact safe_bind (im hEnv hm) fun _ hmv _ =>
      safe_bind (ik hEnv hk) fun _ hkv _ =>
        safe_bind (id hEnv hd) fun _ hdv _ => getOutcome_sound hmv hkv hdv hi

def FreeIn (i : Nat) : CoreExpr → Prop
  | .var j => i = j
  | .at _ expr | .someQ expr | .inc expr => FreeIn i expr
  | .entry _ l r | .seq l r => FreeIn i l ∨ FreeIn i r
  | .letE _ value body => FreeIn i value ∨ FreeIn (i + 1) body
  | .ifE a b c | .get a b c => FreeIn i a ∨ FreeIn i b ∨ FreeIn i c
  | _ => False

def MatchesFreeEnv (venv : VEnv) (tenv : TEnv) (expr : CoreExpr) : Prop :=
  ∀ i t, FreeIn i expr → tenv[i]?.join = some t → ∃ v, venv[i]? = some v ∧ HasType v t

private theorem constrain_slot_congr (f : Ty → Ty) (j : Nat) {i : Nat} {l r : TEnv}
    (h : l[i]? = r[i]?) : (constrain l j f)[i]? = (constrain r j f)[i]? := by
  by_cases hij : j = i
  · subst j
    simp [constrain, h]
  · simp [constrain, List.getElem?_modify_ne _ _ hij, h]

private theorem refine_slot_congr (test : CoreExpr) (branch : Bool) {i : Nat} {l r : TEnv}
    (h : l[i]? = r[i]?) : (refineEnv l test branch)[i]? = (refineEnv r test branch)[i]? := by
  cases ht : test.bare <;> simp only [refineEnv, ht] <;> try exact h
  · split <;> exact constrain_slot_congr _ _ h
  · split <;> try first | exact h | exact constrain_slot_congr _ _ h
    split <;> (first | exact h | exact constrain_slot_congr _ _ h)

private theorem infer_congr (expr : CoreExpr) {l r : TEnv}
    (h : ∀ i, FreeIn i expr → l[i]? = r[i]?) : infer l expr = infer r expr := by
  induction expr generalizing l r with
  | «at» span expr ih => simp [infer, ih h]
  | inc arg ih | someQ arg ih => simp [infer, ih h]
  | var i => simp [infer, h i rfl]
  | entry k a b ia ib | seq a b ia ib =>
    simp [infer, ia (fun i hi => h i (.inl hi)), ib (fun i hi => h i (.inr hi))]
  | get a b c ia ib ic =>
    simp [infer, ia (fun i hi => h i (.inl hi)), ib (fun i hi => h i (.inr (.inl hi))),
      ic (fun i hi => h i (.inr (.inr hi)))]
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

/-- An arity error is detected before evaluating arguments. An `inc` type error
    requires its argument to evaluate to a value. -/
inductive CallReady (venv : VEnv) : CoreExpr → Prop
  | spanned : CallReady venv call → CallReady venv (.at span call)
  | inc : run venv arg = .ok value → CallReady venv (.inc arg)
  | wrongArity : CallReady venv (.wrongArity op count)

private theorem definiteTypeError_sound_raw {tenv : TEnv} {venv : VEnv} {call : CoreExpr}
    {code : String} {expected actual : Option Ty}
    (hEnv : MatchesEnv venv tenv) (hCall : CallReady venv call)
    (hc : (infer tenv call).verdict = .definiteTypeError code expected actual)
    (fuel : Nat) (hf : call.cost ≤ fuel) :
    ∃ operation, eval fuel venv call = .error (.typeError operation) := by
  induction hCall with
  | @spanned call span hCall ih =>
    have hSub : call.cost ≤ fuel := by simp [CoreExpr.cost] at hf; omega
    obtain ⟨op, hop⟩ := ih (by simpa only [infer, child] using hc) hSub
    exact ⟨op, by simpa only [eval, ite_eq_left hf, ite_eq_left hSub, run] using hop⟩
  | @inc arg value hArg =>
    have hCode : code = "inc" := by
      cases ha : (infer tenv arg).verdict <;>
        simp [infer, withType, ha, blocked, result] at hc
      rename_i a
      cases hi : intCoverage a <;> simp [hi] at hc
      exact hc.1.symm
    subst code
    exact ⟨"inc", incTypeError_sound hEnv hArg hc fuel hf⟩
  | @wrongArity op count => exact ⟨op, by simp [eval, hf, run]⟩

theorem definiteTypeError_sound {tenv : TEnv} {venv : VEnv} {call : CoreExpr}
    {code : String} {expected actual : Option Ty}
    (hEnv : MatchesFreeEnv venv tenv call) (hCall : CallReady venv call)
    (hc : checkExpr tenv call = .definiteTypeError code expected actual)
    (fuel : Nat) (hf : call.cost ≤ fuel) :
    ∃ operation, eval fuel venv call = .error (.typeError operation) := by
  obtain ⟨restricted, hr, heq⟩ := restrict_env hEnv
  rw [checkExpr, ← infer_congr call heq] at hc
  obtain ⟨_, _, hRaw⟩ := limitVerdict_definite hc
  exact definiteTypeError_sound_raw hr hCall hRaw fuel hf

end Cljsound
