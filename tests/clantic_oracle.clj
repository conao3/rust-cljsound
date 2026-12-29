(ns clantic-oracle
  (:require [clojure.java.shell :refer [sh]]
            [clojure.string :as str]
            [clojure.test.check :as tc]
            [clojure.test.check.generators :as gen]
            [clojure.test.check.properties :as prop]
            [conao3.clantic :as c]))

(def samples
  (gen/let [mode (gen/elements [:strict :lax])
            path (gen/vector (gen/elements [:row :data :profile]) 1 3)
            n gen/small-integer
            present (gen/elements [:missing :nil :value])
            rank-present? gen/boolean
            supplied? gen/boolean
            vector-type (gen/elements [[:int] [:vector :int]])
            items (gen/vector gen/small-integer 0 6)
            kind (gen/elements [:red :blue])
            text gen/string-alphanumeric
            flag gen/boolean
            number? gen/boolean]
    (let [encode (if (= mode :lax) str identity)
          wrap #(assoc-in {} path %)
          schema {:score :int :bonus [:optional :int] :limit [:default :int (encode n)]
                  :rank [:nullable :int] :items vector-type :kind [:enum :red :blue]
                  :choice [:or :int :string] :active :boolean :tag :keyword
                  :open [:map [:label :string]]}
          row (cond-> {:score (encode n) :rank (when rank-present? (encode n))
                       :items (mapv encode items) :active (encode flag)
                       :kind (if (= mode :lax) (name kind) kind) :tag kind
                       :choice (if number? (encode n) (str "x" text))
                       :open {:label text :extra n} :extra n}
                supplied? (assoc :limit (encode (inc n)))
                (= present :nil) (assoc :bonus nil)
                (= present :value) (assoc :bonus (encode n)))]
      {:schema (wrap schema) :raw (wrap row) :path path :opts {:coercion mode}
       :expected (-> row
                     (dissoc :extra)
                     (assoc :score n :rank (when rank-present? n) :active flag :kind kind
                            :items items :limit (if supplied? (inc n) n)
                            :choice (if number? n (str "x" text)))
                     (cond-> (= present :value) (assoc :bonus n)))})))

(defmacro operations [& forms]
  `[~@(for [form forms] `['~form (fn [~'row] ~form)])])

(def safe
  (operations
    (inc (:score row))
    (inc (:limit row))
    (count (:items row))
    (if-some [item (first (:items row))] (inc item) 0)
    (count (:label (:open row)))
    (inc (:extra (:open row)))
    (if (some? (:bonus row)) (inc (:bonus row)) 0)
    (if (some? (:rank row)) (inc (:rank row)) 0)))

(def unsafe
  '[[definite (inc (:extra row))]
    [possible (inc (:bonus row))]
    [possible (inc (:rank row))]
    [possible (inc (:choice row))]
    [definite (inc (:kind row))]
    [definite (inc (:tag row))]
    [definite (inc (:active row))]
    [definite (inc (:items row))]
    [definite (inc (:label (:open row)))]])

(defn probe [api i path opts expr]
  (let [value (case api
                :validate (list* 'c/validate 'schema 'raw (when opts [opts]))
                :validator '(validator raw)
                :decoder 'success)
        row (reduce #(list %2 %1) value path)
        body (list 'let ['row row] expr)]
    (list 'defn (symbol (str (name api) i)) '[raw]
          (if (= api :decoder)
            (list 'if-let '[success (:ok (c/decode-result decoder raw))] body 0)
            body))))

(defn check! [file {:keys [schema path opts]} probes]
  (let [header ['(ns sample (:require [conao3.clantic :as c]))
                (list 'def 'schema schema)
                (list 'def 'validator (list* 'c/compile-validator 'schema (when opts [opts])))
                (list 'def 'decoder (list* 'c/compile-decoder 'schema (when opts [opts])))]
        cases (for [api [:validate :validator :decoder]
                    [i [code expr]] (map-indexed vector probes)]
                [code (probe api i path opts expr)])
        expected (keep-indexed (fn [i [code]]
                                 (when code [(+ 1 (count header) i) (name code)]))
                               cases)]
    (spit file (str/join "\n" (map pr-str (concat header (map second cases)))))
    (let [{:keys [exit out err]} (sh (first *command-line-args*) "check" (.getPath file))
          actual (for [line (str/split-lines out) :when (seq line)
                       :let [[_ n code] (re-find #":(\d+):\d+: \w+ \[(\w+)-type-error\].*\(under the Clantic return contract\)" line)]]
                   [(some-> n parse-long) code])]
      (when-not (and (= exit (if (seq expected) 1 0)) (= expected actual) (empty? err))
        (throw (ex-info "Unexpected diagnostics" {:expected expected :out out :err err :exit exit}))))))

(defn verify! [file {:keys [schema raw path opts expected] :as sample}]
  (let [decoder (c/compile-decoder schema opts)
        result (c/decode-result decoder raw)
        invalid (assoc-in raw (conj path :score)
                          (if (= :strict (:coercion opts)) "1" "invalid"))
        failure (c/decode-result decoder invalid)
        values [(c/validate schema raw opts) ((c/compile-validator schema opts) raw) (:ok result)]]
    (when-not (and (contains? result :ok) (apply = (assoc-in {} path expected) values))
      (throw (ex-info "Unexpected decoded value" {:values values :result result})))
    (when-not (and (seq (:error failure)) (not (contains? failure :ok)))
      (throw (ex-info "Expected a decoder error" {:result failure})))
    (check! file sample (for [[form _] safe] [nil form]))
    (doseq [value values, [_ f] safe] (f (get-in value path)))
    (check! file sample unsafe)
    true))

(defn default-regression! [file]
  (let [schema {:limit [:default :int "0"]}
        row (c/validate schema {})]
    (check! file {:schema schema} '[[nil (inc (:limit row))]])
    (check! file {:schema schema} '[[definite (inc (:missing row))]])
    (when-not (= 1 (inc (:limit row)))
      (throw (ex-info "Expected a coerced integer default" {:row row})))))

(defn run-oracle! [file]
  (default-regression! file)
  (let [result (tc/quick-check 150 (prop/for-all [sample samples] (verify! file sample))
                               :seed 33824)]
    (when-not (:pass? result)
      (throw (ex-info "Clantic oracle failed"
                      {:seed (:seed result) :sample (get-in result [:shrunk :smallest])}
                      (:result (:shrunk result)))))
    (println "Clantic and cljsound agree on" (:num-tests result) "generated cases and 1 default regression")))

(let [file (java.io.File/createTempFile "clantic-oracle" ".clj")]
  (try (run-oracle! file)
       (finally (.delete file) (shutdown-agents))))
