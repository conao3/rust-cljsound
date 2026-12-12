import Cljsound.Semantics

open Cljsound

private def n := CoreExpr.kw "n"
private def lookup (m : CoreExpr) := CoreExpr.get m n .nil
private def withN (v : CoreExpr) := CoreExpr.entry "n" v .emptyMap
private def vec1 (e : CoreExpr) := CoreExpr.vectorCons e .emptyVector
private def bindIf (useSome : Bool) (value yes no : CoreExpr) :=
  CoreExpr.letE ⟨0, 0⟩ value
    (.ifE (if useSome then .someQ (.var 0) else .var 0) yes no)

private def casesToCompare : List (String × CoreExpr) :=
  [ ("inc", .inc (.int64 7))
  , ("overflow", .inc (.int64 9223372036854775807))
  , ("inc-string", .inc (.str "7"))
  , ("inc-nil", .inc .nil)
  , ("inc-bool", .inc (.bool true))
  , ("inc-keyword", .inc n)
  , ("inc-map", .inc .emptyMap)
  , ("inc-arity", .wrongArity "inc" 2)
  , ("get-arity", .wrongArity "get" 1)
  , ("keyword-arity", .wrongArity "keyword lookup" 0)
  , ("some-arity", .wrongArity "some?" 2)
  , ("default", .get .emptyMap n (.int64 0))
  , ("present-nil", .get (withN .nil) n (.int64 0))
  , ("no-default", lookup .emptyMap)
  , ("keyword-lookup", lookup (withN (.int64 7)))
  , ("keyword-default", .get .emptyMap n (.str "absent"))
  , ("different-key-type", .get (withN (.int64 7)) (.str "n") (.int64 1))
  , ("non-map", .get (.int64 7) n (.int64 1))
  , ("let", .letE ⟨0, 0⟩ (withN (.int64 7)) (.inc (lookup (.var 0))))
  , ("false-branch", .ifE (.bool false) (.str "then") (.str "else"))
  , ("true-branch", .ifE (.int64 0) (.str "then") (.str "else"))
  , ("some-nil", .someQ .nil)
  , ("some-false", .someQ (.bool false))
  , ("eager-default", .get (withN (.int64 7)) n (.inc (.str "7")))
  , ("if-let-false", bindIf false (.bool false) (.var 0) (.str "else"))
  , ("if-let-shadow", .letE ⟨0, 0⟩ (.int64 8) (bindIf false .nil (.var 0) (.var 1)))
  , ("if-some-false", bindIf true (.bool false) (.var 0) (.str "else"))
  , ("when-let-body", bindIf false (.int64 7) (.seq (.int64 0) (.inc (.var 0))) .nil)
  , ("when-let-nil", bindIf false .nil (.inc .nil) .nil)
  , ("first-empty", .collection .first .emptyVector)
  , ("first-value", .collection .first (vec1 (.int64 7)))
  , ("rest-nil", .collection .count (.collection .rest .nil))
  , ("rest-vector", .collection .first (.collection .rest (.vectorCons .nil (vec1 (.int64 8)))))
  , ("next-singleton", .collection .next (vec1 (.int64 1)))
  , ("next-vector", .collection .first (.collection .next (.vectorCons .nil (vec1 (.int64 8)))))
  , ("count-utf16", .collection .count (.str "a🐈"))
  , ("count-map", .collection .count (withN .nil))
  , ("assoc-replaces", lookup (.assoc (withN .nil) n (.int64 5)))
  , ("assoc-inserts", lookup (.assoc .nil n (.int64 5)))
  , ("conj-vector", .collection .first (.conj (vec1 (.int64 1)) (.int64 2)))
  , ("conj-seq", .collection .first (.conj (.collection .rest .nil) (.int64 2)))
  , ("conj-nil", .collection .first (.conj .nil (.int64 5)))
  , ("add", .numeric .add (.int64 4) (.int64 3))
  , ("add-overflow", .numeric .add (.int64 9223372036854775807) (.int64 1))
  , ("negate", .numeric .sub (.int64 0) (.int64 4))
  , ("subtract", .numeric .sub (.numeric .sub (.int64 12) (.int64 3)) (.int64 2))
  , ("add-empty", .int64 0)
  , ("add-unary", .numericIdentity false (.int64 4))
  , ("add-unary-nil", .numericIdentity false .nil)
  , ("mul-unary-nil", .numericIdentity true .nil)
  , ("mul-unary-string", .numericIdentity true (.str "7"))
  , ("mul-overflow", .numeric .mul (.int64 9223372036854775807) (.int64 2))
  , ("mul", .numeric .mul (.int64 5) (.int64 (-2)))
  , ("mul-empty", .int64 1)
  , ("lt", .numeric .lt (.int64 (-1)) (.int64 0))
  , ("le", .numeric .le (.int64 1) (.int64 1))
  , ("gt", .numeric .gt (.int64 (-4)) (.int64 9))
  , ("ge", .numeric .ge (.int64 9) (.int64 4))
  , ("eq", .numeric .eq (.int64 9) (.int64 9))
  , ("lt-unary", .seq (.str "not a number") (.bool true))
  , ("lt-chain", .ifE (.numeric .lt (.int64 1) (.int64 2))
      (.numeric .lt (.int64 2) (.int64 3)) (.bool false))
  , ("lt-short-circuit", .ifE (.numeric .lt (.int64 2) (.int64 1))
      (.numeric .lt (.int64 1) (.str "not reached")) (.bool false))
  , ("lt-first-pair-type", .ifE (.numeric .lt (.str "text") (.int64 2))
      (.numeric .lt (.int64 2) (.int64 3)) (.bool false))
  , ("add-variadic-type", .numeric .add (.numeric .add (.int64 1) (.str "text")) (.int64 3))
  , ("add-type-error", .numeric .add (.str "7") (.int64 2))
  , ("lt-arity", .wrongArity "<" 0)
  , ("contract-present-key", .inc (lookup (withN (.int64 0))))
  , ("contract-absent-key", .inc (.get (withN (.int64 0)) (.kw "typo") .nil))
  , ("destruct-map-key", .letE ⟨0, 0⟩ (.destructMap (withN (.int64 7)))
      (.letE ⟨0, 0⟩ (lookup (.var 0)) (.inc (.var 0))))
  , ("destruct-map-or-absent", .letE ⟨0, 0⟩ (.destructMap .emptyMap)
      (.letE ⟨0, 0⟩ (.get (.var 0) n (.int64 5)) (.inc (.var 0))))
  , ("destruct-map-or-present-nil", .letE ⟨0, 0⟩ (.destructMap (withN .nil))
      (.letE ⟨0, 0⟩ (.get (.var 0) n (.int64 5)) (.inc (.var 0))))
  , ("destruct-map-as", .letE ⟨0, 0⟩ (.destructMap (withN (.int64 3)))
      (.letE ⟨0, 0⟩ (.var 0) (.inc (lookup (.var 0)))))
  , ("when-true", .ifE (.bool true) (.inc (.int64 2)) .nil)
  , ("when-false", .ifE (.bool false) (.inc .nil) .nil)
  , ("when-not-false", .ifE (.bool false) .nil (.inc (.int64 2)))
  , ("and-short-circuit", .andE (.bool false) (.inc .nil))
  , ("or-first-truthy", .orE (.int64 9) (.str "fallback"))
  , ("or-second", .orE .nil (.int64 9))
  , ("and-nil", .andE .nil (.int64 1))
  , ("and-both", .andE (.int64 0) (.str "b"))
  , ("and-type-error", .andE (.bool true) (.inc .nil))
  , ("or-false-nil", .orE (.bool false) .nil)
  , ("or-short-circuit", .orE (.int64 1) (.inc (.str "x")))
  , ("not-nil", .notE .nil)
  , ("not-false", .notE (.bool false))
  , ("not-zero", .notE (.int64 0))
  , ("not-arity", .wrongArity "not" 2)
  , ("nil?-nil", .notE (.someQ .nil))
  , ("nil?-false", .notE (.someQ (.bool false)))
  , ("nil?-zero", .notE (.someQ (.int64 0)))
  , ("nil?-arity", .wrongArity "nil?" 0)
  , ("if-nil?-else", .letE ⟨0, 0⟩ (.str "a")
      (.ifE (.notE (.someQ (.var 0))) (.bool false) (.var 0)))
  , ("if-or-nil?-then", .letE ⟨0, 0⟩ .nil
      (.ifE (.orE (.bool false) (.notE (.someQ (.var 0)))) (.int64 0) (.inc (.var 0))))
  , ("and-some?-operand", .letE ⟨0, 0⟩ (.int64 4)
      (.andE (.someQ (.var 0)) (.inc (.var 0))))
  , ("if-some?-else-nil", .letE ⟨0, 0⟩ .nil
      (.ifE (.someQ (.var 0)) (.bool false) (.inc (.var 0))))
  , ("or-local-nil", .letE ⟨0, 0⟩ .nil (.orE (.var 0) (.inc (.var 0))))
  , ("and-nil?-operand", .letE ⟨0, 0⟩ .nil
      (.andE (.notE (.someQ (.var 0))) (.inc (.var 0))))
  , ("thread-first", .letE ⟨0, 0⟩ (withN (.int64 5))
      (.letE ⟨0, 0⟩ (.assoc (.var 0) (.kw "m") (.int64 2))
        (.inc (lookup (.var 0)))))
  , ("thread-last", .letE ⟨0, 0⟩ (.int64 3)
      (.numeric .sub (.int64 10) (.var 0)))
  , ("some-thread-nil", .letE ⟨0, 0⟩ (withN .nil)
      (.letE ⟨0, 0⟩ (.ifE (.someQ (.var 0)) (lookup (.var 0)) .nil)
        (.ifE (.someQ (.var 0)) (.inc (.var 0)) .nil)))
  , ("some-thread-val", .letE ⟨0, 0⟩ (withN (.int64 4))
      (.letE ⟨0, 0⟩ (.ifE (.someQ (.var 0)) (lookup (.var 0)) .nil)
        (.ifE (.someQ (.var 0)) (.inc (.var 0)) .nil)))
  , ("cond-thread", .letE ⟨0, 0⟩ (withN (.int64 1))
      (.letE ⟨0, 0⟩ (.ifE (.bool true) (.assoc (.var 0) n (.int64 8)) (.var 0))
        (lookup (.var 0))))
  ]

private def observe : Outcome → String
  | .ok .nil => "nil"
  | .ok (.bool b) => s!"bool:{b}"
  | .ok (.int64 n) => s!"int:{n}"
  | .ok (.str s) => s!"string:{s}"
  | .ok _ => "unexpected-value"
  | .error (.runtimeError "long-overflow") => "overflow"
  | .error (.typeError op) => s!"type-error:{op}"
  | .error _ => "unexpected-failure"

def main : IO Unit :=
  for (label, expr) in casesToCompare do
    IO.println s!"{label}\t{observe (eval expr.cost [] expr)}"
