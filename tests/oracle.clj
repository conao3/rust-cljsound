(when-not (= "1.12.7" (clojure-version))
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
   ["eager-default" '(get {:n 7} :n (inc "7"))]])

(defn arity-outcome [form]
  (str "type-error:" (if (keyword? (first form)) "keyword lookup" (first form))))

(defn report-failure [label phase ^Throwable error]
  (let [root (last (take-while some? (iterate ex-cause error)))]
    (binding [*out* *err*]
      (prn {:case label
            :phase phase
            :class (str (type error))
            :cause (str (type root))
            :message (ex-message root)}))))

(defn observe [label form]
  (try
    (let [value (eval form)]
      (cond
        (nil? value) "nil"
        (instance? Boolean value) (str "bool:" value)
        (instance? Long value) (str "long:" value)
        (string? value) (str "string:" value)
        :else (throw (ex-info "Unexpected value" {:form form :value value}))))
    (catch ArithmeticException e
      (report-failure label :execution e)
      "overflow")
    (catch ClassCastException e
      (report-failure label :execution e)
      "type-error:inc")
    (catch NullPointerException e
      (report-failure label :execution e)
      "type-error:inc")
    (catch clojure.lang.ArityException e
      (report-failure label :execution e)
      (arity-outcome form))
    (catch clojure.lang.Compiler$CompilerException e
      (report-failure label (-> e ex-data :clojure.error/phase) e)
      (if (instance? clojure.lang.ArityException (ex-cause e))
        (arity-outcome form)
        (throw e)))))

(doseq [[label form] cases]
  (println (str label "\t" (observe label form))))
