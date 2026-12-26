(when-not (= "1.12.8" (clojure-version))
  (throw (ex-info "Unexpected Clojure version" {:actual (clojure-version)})))

(def cases
  [["inc" '(inc 7)]
   ["overflow" '(inc 9223372036854775807)]
   ["inc-string" '(inc "7")]
   ["inc-nil" '(inc nil)]
   ["inc-bool" '(inc true)]
   ["inc-keyword" '(inc :n)]
   ["inc-map" '(inc {})]
   ["inc-arity" '(inc 1 2)]
   ["get-arity" '(get {})]
   ["keyword-arity" '(:n)]
   ["some-arity" '(some? 1 2)]
   ["default" '(get {} :n 0)]
   ["present-nil" '(get {:n nil} :n 0)]
   ["no-default" '(get {} :n)]
   ["keyword-lookup" '(:n {:n 7})]
   ["keyword-default" '(:n {} "absent")]
   ["different-key-type" '(get {:n 7} "n" 1)]
   ["non-map" '(get 7 :n 1)]
   ["let" '(let [m {:n 7}] (inc (get m :n)))]
   ["false-branch" '(if false "then" "else")]
   ["true-branch" '(if 0 "then" "else")]
   ["some-nil" '(some? nil)]
   ["some-false" '(some? false)]
   ["eager-default" '(get {:n 7} :n (inc "7"))]
   ["if-let-false" '(if-let [x false] x "else")]
   ["if-let-shadow" '(let [x 8] (if-let [x nil] x x))]
   ["if-some-false" '(if-some [x false] x "else")]
   ["when-let-body" '(when-let [x 7] 0 (inc x))]
   ["when-let-nil" '(when-let [x nil] (inc nil))]
   ["last-empty" '(last [])]
   ["last-list" '(last (list 1 2))]
   ["second" '(second [nil 7])]
   ["seq-empty" '(seq [])]
   ["vec-nil" '(count (vec nil))]
   ["seq-test" '(seq? (seq [nil]))]
   ["map-test" '(map? (hash-map :n nil))]
   ["key-nil" '(contains? {:n nil} :n)]
   ["set-miss" '(contains? #{:n} :k)]
   ["set-hit" '(contains? #{:n} :n)]
   ["truthy-zero" '(boolean 0)]
   ["zero-dec" '(zero? (dec 1))]
   ["mapv-inc" '(last (mapv inc [7]))]
   ["reduce-conj" '(first (reduce conj [] [7]))]
   ["into-vector" '(vector? (into [] nil))]
   ["first-empty" '(first [])]
   ["first-value" '(first [7])]
   ["rest-nil" '(count (rest nil))]
   ["rest-vector" '(first (rest [nil 8]))]
   ["next-singleton" '(next [1])]
   ["next-vector" '(first (next [nil 8]))]
   ["count-utf16" '(count "a🐈")]
   ["count-map" '(count {:n nil})]
   ["assoc-replaces" '(:n (assoc {:n nil} :n 5))]
   ["assoc-inserts" '(:n (assoc nil :n 5))]
   ["conj-vector" '(first (conj [1] 2))]
   ["conj-seq" '(first (conj (rest nil) 2))]
   ["conj-nil" '(first (conj nil 5))]
   ["add" '(+ 4 3)]
   ["add-overflow" '(+ 9223372036854775807 1)]
   ["negate" '(- 4)]
   ["subtract" '(- 12 3 2)]
   ["add-empty" '(+)]
   ["add-unary" '(+ 4)]
   ["add-unary-nil" '(+ nil)]
   ["mul-unary-nil" '(* nil)]
   ["mul-unary-string" '(* "7")]
   ["mul-overflow" '(* 9223372036854775807 2)]
   ["mul" '(* 5 -2)]
   ["mul-empty" '(*)]
   ["lt" '(< -1 0)]
   ["le" '(<= 1 1)]
   ["gt" '(> -4 9)]
   ["ge" '(>= 9 4)]
   ["eq" '(== 9 9)]
   ["lt-unary" '(< "not a number")]
   ["lt-chain" '(< 1 2 3)]
   ["lt-short-circuit" '(< 2 1 "not reached")]
   ["lt-first-pair-type" '(< "text" 2 3)]
   ["add-variadic-type" '(+ 1 "text" 3)]
   ["add-type-error" '(+ "7" 2)]
   ["lt-arity" '(<)]
   ["contract-present-key" '(inc (:n {:n 0}))]
   ["contract-absent-key" '(inc (:typo {:n 0}))]
   ["destruct-map-key" '(let [{:keys [n]} {:n 7}] (inc n))]
   ["destruct-map-or-absent" '(let [{:keys [n] :or {n 5}} {}] (inc n))]
   ["destruct-map-or-present-nil" '(let [{:keys [n] :or {n 5}} {:n nil}] (inc n))]
   ["destruct-map-as" '(let [{:keys [n] :as m} {:n 3}] (inc (:n m)))]
   ["when-true" '(when true (inc 2))]
   ["when-false" '(when false (inc nil))]
   ["when-not-false" '(when-not false (inc 2))]
   ["and-short-circuit" '(and false (inc nil))]
   ["or-first-truthy" '(or 9 "fallback")]
   ["or-second" '(or nil 9)]
   ["and-nil" '(and nil 1)]
   ["and-both" '(and 0 "b")]
   ["and-type-error" '(and true (inc nil))]
   ["or-false-nil" '(or false nil)]
   ["or-short-circuit" '(or 1 (inc "x"))]
   ["not-nil" '(not nil)]
   ["not-false" '(not false)]
   ["not-zero" '(not 0)]
   ["not-arity" '(not 1 2)]
   ["nil?-nil" '(nil? nil)]
   ["nil?-false" '(nil? false)]
   ["nil?-zero" '(nil? 0)]
   ["nil?-arity" '(nil?)]
   ["if-nil?-else" '(let [x "a"] (if (nil? x) false x))]
   ["if-or-nil?-then" '(let [x nil] (if (or false (nil? x)) 0 (inc x)))]
   ["and-some?-operand" '(let [x 4] (and (some? x) (inc x)))]
   ["if-some?-else-nil" '(let [x nil] (if (some? x) false (inc x)))]
   ["or-local-nil" '(let [x nil] (or x (inc x)))]
   ["and-nil?-operand" '(let [x nil] (and (nil? x) (inc x)))]
   ["thread-first" '(-> {:n 5} (assoc :m 2) :n inc)]
   ["thread-last" '(->> 3 (- 10))]
   ["some-thread-nil" '(some-> {:n nil} :n inc)]
   ["some-thread-val" '(some-> {:n 4} :n inc)]
   ["cond-thread" '(:n (cond-> {:n 1} true (assoc :n 8)))]])

(def core->operator
  {"clojure.core/inc" "inc"
   "clojure.core/+" "+"
   "clojure.core/-" "-"
   "clojure.core/*" "*"
   "clojure.core/<" "<"
   "clojure.core/<=" "<="
   "clojure.core/>" ">"
   "clojure.core/>=" ">="
   "clojure.core/==" "=="
   "clojure.core/get" "get"
   "clojure.core/some?" "some?"
   "clojure.core/nil?" "nil?"
   "clojure.core/not" "not"
   "clojure.core/first" "first"
   "clojure.core/rest" "rest"
   "clojure.core/next" "next"
   "clojure.core/count" "count"
   "clojure.core/assoc" "assoc"
   "clojure.core/conj" "conj"})

(defn demunge-operator [^String raw-name]
  (when raw-name
    (if (or (= "clojure.lang.Keyword" raw-name)
            (clojure.string/starts-with? raw-name ":"))
      "keyword lookup"
      (let [demunged (if (clojure.string/includes? raw-name "/")
                       raw-name
                       (clojure.lang.Compiler/demunge raw-name))
            base (first (clojure.string/split demunged #"--inliner"))]
        (get core->operator base)))))

(defn arity-outcome [form ^Throwable error]
  (let [op (or (when (instance? clojure.lang.ArityException error)
                 (demunge-operator (.-name ^clojure.lang.ArityException error)))
               (some (fn [^StackTraceElement frame]
                       (demunge-operator (.getClassName frame)))
                     (.getStackTrace error))
               (let [head (first form)]
                 (cond
                   (keyword? head) "keyword lookup"
                   (#{'inc '+ '- '* '< '<= '> '>= '== 'get 'some? 'nil? 'not
                      'first 'rest 'next 'count 'assoc 'conj} head) (str head)
                   :else nil)))]
    (if op
      (str "type-error:" op)
      (throw (ex-info "Could not determine arity operator"
                      {:form form :error error})))))

(defn report-failure [label phase ^Throwable error]
  (let [root (last (take-while some? (iterate ex-cause error)))]
    (binding [*out* *err*]
      (prn {:case label
            :phase phase
            :class (str (type error))
            :cause (str (type root))
            :message (ex-message root)}))))

(def method->operator
  {"inc" "inc"
   "incP" "inc"
   "unchecked_inc" "inc"
   "add" "+"
   "addP" "+"
   "unchecked_add" "+"
   "minus" "-"
   "minusP" "-"
   "unchecked_minus" "-"
   "multiply" "*"
   "multiplyP" "*"
   "unchecked_multiply" "*"
   "lt" "<"
   "lte" "<="
   "gt" ">"
   "gte" ">="
   "equiv" "=="})

(defn stack-operator [^Throwable error]
  (let [root (last (take-while some? (iterate ex-cause error)))]
    (some (fn [^StackTraceElement frame]
            (let [cls (.getClassName frame)]
              (if (= "clojure.lang.Numbers" cls)
                (get method->operator (.getMethodName frame))
                (demunge-operator cls))))
          (.getStackTrace ^Throwable root))))

(defn type-error-outcome [form ^Throwable error]
  (if-let [op (stack-operator error)]
    (str "type-error:" op)
    (let [head (first form)]
      (if (#{'inc '+ '- '* '< '<= '> '>= '==} head)
        (str "type-error:" head)
        (throw (ex-info "Could not determine failing operator from stack trace"
                        {:form form :error error}))))))

(defn observe [label form]
  (try
    (let [value (eval form)]
      (cond
        (nil? value) "nil"
        (instance? Boolean value) (str "bool:" value)
        (int? value) (str "int:" value)
        (string? value) (str "string:" value)
        :else (throw (ex-info "Unexpected value" {:form form :value value}))))
    (catch ArithmeticException e
      (report-failure label :execution e)
      "overflow")
    (catch ClassCastException e
      (report-failure label :execution e)
      (type-error-outcome form e))
    (catch NullPointerException e
      (report-failure label :execution e)
      (type-error-outcome form e))
    (catch clojure.lang.ArityException e
      (report-failure label :execution e)
      (arity-outcome form e))
    (catch clojure.lang.Compiler$CompilerException e
      (report-failure label (-> e ex-data :clojure.error/phase) e)
      (if (instance? clojure.lang.ArityException (ex-cause e))
        (arity-outcome form (ex-cause e))
        (throw e)))))

(doseq [[label form expected]
        [["self-check-compound-add" '(let [x "7"] (+ x 1)) "type-error:+"]
         ["self-check-compound-sub" '(when true (- nil 1)) "type-error:-"]
         ["self-check-compound-unary-mul" '(let [x "7"] (* x)) "type-error:*"]
         ["self-check-compound-lt" '(and true (< "x" 1)) "type-error:<"]
         ["self-check-compound-arity" '(when true (not 1 2)) "type-error:not"]
         ["self-check-compound-kw-arity" '(let [_ 1] (:n)) "type-error:keyword lookup"]]]
  (let [actual (observe label form)]
    (when-not (= expected actual)
      (throw (ex-info "Oracle operator attribution self-check failed"
                      {:label label :expected expected :actual actual})))))

(doseq [[label form] cases]
  (println (str label "\t" (observe label form))))
