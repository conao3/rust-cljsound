import Cljsound.Checker

namespace Cljsound

def limitFinding (finding : Finding) : Finding :=
  { finding with verdict := limitVerdict finding.verdict }

def checkModule (exprs : List CoreExpr) : List (Verdict × List Finding) :=
  exprs.map fun expr =>
    let checked := infer [] expr
    (limitVerdict checked.verdict, checked.findings.map limitFinding)

def Span.contains (span : Span) (cursor : UInt64) : Bool :=
  span.start <= cursor && cursor < span.stop

theorem Span.contains_iff (span : Span) (cursor : UInt64) :
    span.contains cursor = true ↔ span.start ≤ cursor ∧ cursor < span.stop := by
  simp [Span.contains]

def spanWidth (f : Finding) : UInt64 := f.span.stop - f.span.start

def hoverAt (findings : List Finding) (cursor : UInt64) : Option Finding :=
  findings.foldr (fun f (best : Option Finding) =>
    if f.span.contains cursor &&
        (best.map fun hit =>
          decide (spanWidth f ≤ spanWidth hit)).getD true
    then some f else best) none

theorem checkModule_agrees_with_checkExpr (exprs : List CoreExpr) :
    (checkModule exprs).map Prod.fst = exprs.map (checkExpr []) := by
  simp [checkModule, checkExpr, List.map_map, Function.comp_def]

theorem checkModule_cons (expr : CoreExpr) (rest : List CoreExpr) :
    checkModule (expr :: rest) =
      (checkExpr [] expr, (infer [] expr).findings.map limitFinding) :: checkModule rest :=
  rfl

theorem hoverAt_nil (cursor : UInt64) : hoverAt [] cursor = none := rfl

theorem hoverAt_cons (f : Finding) (rest : List Finding) (cursor : UInt64) :
    hoverAt (f :: rest) cursor =
      if f.span.contains cursor then
        match hoverAt rest cursor with
        | none => some f
        | some best => if spanWidth f ≤ spanWidth best then some f else some best
      else hoverAt rest cursor := by
  change (if f.span.contains cursor &&
      ((hoverAt rest cursor).map fun hit => decide (spanWidth f ≤ spanWidth hit)).getD true
    then some f else hoverAt rest cursor) = _
  cases f.span.contains cursor <;> cases hoverAt rest cursor <;> simp

theorem hoverAt_agrees_with_findings {findings : List Finding} {cursor : UInt64} {f : Finding}
    (h : hoverAt findings cursor = some f) : f ∈ findings ∧ f.span.contains cursor = true := by
  induction findings with
  | nil => simp [hoverAt_nil] at h
  | cons head rest ih =>
    rw [hoverAt_cons] at h
    by_cases contains : head.span.contains cursor = true
    · simp only [contains, ite_true] at h
      cases found : hoverAt rest cursor with
      | none => simp [found] at h; subst f; exact ⟨by simp, contains⟩
      | some best =>
        by_cases hWidth : spanWidth head ≤ spanWidth best
        · simp [found, hWidth] at h; subst f; exact ⟨by simp, contains⟩
        · simp [found, hWidth] at h
          subst f
          obtain ⟨mem, hit⟩ := ih found
          exact ⟨List.mem_cons_of_mem _ mem, hit⟩
    · simp [contains] at h
      obtain ⟨mem, hit⟩ := ih h
      exact ⟨List.mem_cons_of_mem _ mem, hit⟩

end Cljsound
