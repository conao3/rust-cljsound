import Cljsound.Soundness

namespace Cljsound

-- Keyword sets use a private map representation only for membership queries.
theorem keywordSet_contains (keys : List String) (key : String) :
    collectionValue (.containsKey key) (.hmap (keys.map fun k => (k, .nil))) =
      .ok (.bool (keys.contains key)) := by
  suffices h : ((keys.map fun k => (k, Val.nil)).lookup key).isSome = keys.contains key by
    simp [collectionValue, h]
  induction keys with
  | nil => rfl
  | cons k ks ih =>
    by_cases he : key = k
    · simp [he]
    · simp [lookup_cons_ne he, ih, he]

-- The resolver binds the input elements eagerly. These folds operate on the
-- resulting slots, so callback execution cannot interleave with argument evaluation.
def mapvBody (f : CoreExpr → CoreExpr) (slots : List CoreExpr) : CoreExpr :=
  slots.foldr (fun x tail => .vectorCons (f x) tail) .emptyVector

theorem mapvBody_sound (env : VEnv) (f : CoreExpr → CoreExpr) (slots : List CoreExpr)
    (t : Ty) (hf : ∀ x ∈ slots, Safe (run env (f x)) t) :
    Safe (run env (mapvBody f slots)) (.vector t) := by
  induction slots with
  | nil => exact ⟨[], rfl, by simp⟩
  | cons x xs ih =>
    change Safe ((run env (f x)).bind fun v =>
      (run env (mapvBody f xs)).bind (consVector v)) (.vector t)
    apply safe_bind (hf x (by simp))
    intro v hv _
    apply safe_bind (ih fun y hy => hf y (by simp [hy]))
    intro vs hvs _
    obtain ⟨items, rfl, hitems⟩ := hvs
    exact ⟨v :: items, rfl, fun y hy => (List.mem_cons.mp hy).elim (· ▸ hv) (hitems y)⟩

def reduceConjBody (init : CoreExpr) (slots : List CoreExpr) : CoreExpr :=
  slots.foldl CoreExpr.conj init

theorem reduceConjBody_sound (env : VEnv) (init : CoreExpr) (slots : List CoreExpr)
    (acc elem : Ty) (ha : Safe (run env init) acc)
    (hs : ∀ x ∈ slots, Safe (run env x) elem) (closed : conjTy elem acc = some acc) :
    Safe (run env (reduceConjBody init slots)) acc := by
  induction slots generalizing init with
  | nil => exact ha
  | cons x xs ih =>
    apply ih (.conj init x) _ (fun y hy => hs y (by simp [hy]))
    exact safe_bind ha fun _ hv _ =>
      safe_bind (hs x (by simp)) fun _ hx _ => conjValue_sound hv hx closed

end Cljsound
