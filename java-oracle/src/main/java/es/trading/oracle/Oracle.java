package es.trading.oracle;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.NoSuchElementException;
import java.util.Optional;
import java.util.stream.Stream;

import io.quarkus.runtime.LaunchMode;
import io.quarkus.runtime.configuration.ConfigUtils;
import io.smallrye.config.Expressions;
import io.smallrye.config.SmallRyeConfig;
import io.smallrye.config.SmallRyeConfigBuilder;

/**
 * Conformance oracle. Two modes:
 *
 * <pre>
 *   Oracle &lt;cases-dir&gt; &lt;output.tsv&gt;          parent: starts one JVM per case and concatenates results
 *   Oracle --child &lt;case-dir&gt; &lt;output.tsv&gt;   child: builds the Quarkus configuration and answers the queries
 * </pre>
 *
 * One process per case because environment variables and working directory can only be set when the
 * JVM starts, and the real configuration reads System.getenv() / user.dir / the classpath.
 *
 * Output format (TSV, UTF-8): query, status (OK|MISSING|ERROR), escaped value, ordinal, source.
 */
public final class Oracle {

    private static final char LIST_SEP = '\u001f';
    private static final char ITEM_SEP = '\u001e';

    private Oracle() {
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 3 && args[0].equals("--child")) {
            runChild(Paths.get(args[1]), Paths.get(args[2]));
        } else if (args.length == 2) {
            runParent(Paths.get(args[0]), Paths.get(args[1]));
        } else {
            System.err.println("Usage: Oracle <cases-dir> <output.tsv>");
            System.exit(2);
        }
    }

    // ---------------------------------------------------------------- parent

    private static void runParent(Path cases, Path output) throws Exception {
        List<Path> dirs = new ArrayList<>();
        try (Stream<Path> s = Files.list(cases)) {
            s.filter(Files::isDirectory).sorted().forEach(dirs::add);
        }
        String java = Paths.get(System.getProperty("java.home"), "bin",
                System.getProperty("os.name").toLowerCase(Locale.ROOT).contains("win") ? "java.exe" : "java").toString();
        String cp = absoluteClasspath(System.getProperty("java.class.path"));

        StringBuilder out = new StringBuilder();
        int failures = 0;
        for (Path dir : dirs) {
            String name = dir.getFileName().toString();
            TestCase testCase = TestCase.read(dir.resolve("case.txt"));
            Path cwd = dir.resolve("cwd").toAbsolutePath();
            Files.createDirectories(cwd);
            Path tmp = Files.createTempFile("oracle-" + name + "-", ".tsv");

            List<String> cmd = new ArrayList<>();
            cmd.add(java);
            cmd.add("-Dfile.encoding=UTF-8");
            cmd.add("-Dstdout.encoding=UTF-8");
            cmd.add("-Dstderr.encoding=UTF-8");
            for (Map.Entry<String, String> e : testCase.sys.entrySet()) {
                cmd.add("-D" + e.getKey() + "=" + e.getValue());
            }
            cmd.add("-cp");
            StringBuilder caseCp = new StringBuilder();
            for (String sub : new String[] { "classpath", "classpath2" }) {
                Path p = dir.resolve(sub).toAbsolutePath();
                if (Files.isDirectory(p)) {
                    caseCp.append(p).append(File.pathSeparator);
                }
            }
            cmd.add(caseCp + cp);
            cmd.add(Oracle.class.getName());
            cmd.add("--child");
            cmd.add(dir.toAbsolutePath().toString());
            cmd.add(tmp.toString());

            ProcessBuilder pb = new ProcessBuilder(cmd);
            pb.directory(cwd.toFile());
            // Controlled environment: only what the case declares (plus what Windows needs).
            Map<String, String> env = pb.environment();
            Map<String, String> base = new LinkedHashMap<>();
            for (String k : new String[] { "SystemRoot", "SYSTEMROOT", "TEMP", "TMP" }) {
                String v = System.getenv(k);
                if (v != null) {
                    base.put(k, v);
                }
            }
            env.clear();
            env.putAll(base);
            env.putAll(testCase.env);
            pb.redirectErrorStream(true);
            pb.redirectOutput(ProcessBuilder.Redirect.PIPE);

            Process proc = pb.start();
            String console = new String(proc.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
            int rc = proc.waitFor();
            if (rc != 0) {
                failures++;
                System.err.println("[" + name + "] the child process ended with code " + rc + "\n" + console);
            }
            for (String line : Files.readAllLines(tmp, StandardCharsets.UTF_8)) {
                out.append(name).append('\t').append(line).append('\n');
            }
            Files.deleteIfExists(tmp);
            System.out.println("[" + name + "] ok");
        }
        Files.writeString(output, out.toString(), StandardCharsets.UTF_8);
        System.out.println("Written " + output + (failures > 0 ? " (with " + failures + " failed cases)" : ""));
    }

    /**
     * The child starts in the case working directory, so the parent classpath (usually relative,
     * e.g. {@code target/classes;target/lib/*}) must be passed with absolute paths and expanded wildcards.
     */
    private static String absoluteClasspath(String cp) throws IOException {
        List<String> res = new ArrayList<>();
        for (String e : cp.split(java.util.regex.Pattern.quote(File.pathSeparator))) {
            if (e.isEmpty()) {
                continue;
            }
            if (e.endsWith("*")) {
                Path dir = Paths.get(e.substring(0, e.length() - 1).isEmpty() ? "." : e.substring(0, e.length() - 1))
                        .toAbsolutePath();
                try (Stream<Path> s = Files.list(dir)) {
                    s.filter(f -> f.getFileName().toString().toLowerCase(Locale.ROOT).endsWith(".jar")).sorted()
                            .forEach(f -> res.add(f.toString()));
                }
            } else {
                res.add(Paths.get(e).toAbsolutePath().toString());
            }
        }
        return String.join(File.pathSeparator, res);
    }

    // ----------------------------------------------------------------- child

    private static void runChild(Path dir, Path output) throws IOException {
        TestCase testCase = TestCase.read(dir.resolve("case.txt"));
        StringBuilder out = new StringBuilder();

        SmallRyeConfig config;
        try {
            SmallRyeConfigBuilder builder = ConfigUtils.configBuilder(LaunchMode.NORMAL);
            for (Map.Entry<String, String> e : testCase.defaults.entrySet()) {
                builder.withDefaultValue(e.getKey(), e.getValue());
            }
            for (String[] m : testCase.mappings) {
                builder.withMapping(Class.forName("es.trading.oracle.Mappings$" + m[0]), m[1]);
            }
            config = builder.build();
        } catch (Throwable t) {
            // If it cannot even be built, every query is an ERROR with the same cause.
            for (String q : testCase.queries) {
                out.append(row(q, "ERROR", "build:" + t.getClass().getSimpleName(), "", ""));
            }
            Files.writeString(output, out.toString(), StandardCharsets.UTF_8);
            return;
        }

        for (String q : testCase.queries) {
            out.append(run(config, q));
        }
        Files.writeString(output, out.toString(), StandardCharsets.UTF_8);
    }

    private static String run(SmallRyeConfig config, String spec) {
        if (spec.equals("profiles")) {
            return row(spec, "OK", String.join(",", config.getProfiles()), "", "");
        }
        int sp = spec.indexOf(' ');
        String kind = spec.substring(0, sp);
        String name = spec.substring(sp + 1);
        try {
            switch (kind) {
                case "s": {
                    io.smallrye.config.ConfigValue cv = config.getConfigValue(name);
                    return value(spec, cv);
                }
                case "raw": {
                    io.smallrye.config.ConfigValue cv = Expressions
                            .withoutExpansion(() -> config.getConfigValue(name));
                    return value(spec, cv);
                }
                case "long":
                    return row(spec, "OK", String.valueOf(config.getValue(name, Long.class)), "", "");
                case "double":
                    return row(spec, "OK", String.valueOf(config.getValue(name, Double.class)), "", "");
                case "dur": {
                    java.time.Duration d = config.getValue(name, java.time.Duration.class);
                    java.math.BigInteger n = java.math.BigInteger.valueOf(d.getSeconds())
                            .multiply(java.math.BigInteger.valueOf(1_000_000_000L))
                            .add(java.math.BigInteger.valueOf(d.getNano()));
                    return row(spec, "OK", n.toString(), "", "");
                }
                case "bool":
                    return row(spec, "OK", String.valueOf(config.getValue(name, Boolean.class)), "", "");
                case "list": {
                    List<String> l = config.getValues(name, String.class);
                    return row(spec, "OK", String.join(String.valueOf(LIST_SEP), l), "", "");
                }
                case "dump": {
                    int sp2 = name.indexOf(' ');
                    String mappingKind = name.substring(0, sp2);
                    String prefix = name.substring(sp2 + 1);
                    Class<?> cls = Class.forName("es.trading.oracle.Mappings$" + mappingKind);
                    Object o = config.getConfigMapping(cls, prefix);
                    return row(spec, "OK", dump(o, cls), "", "");
                }
                case "idx": {
                    List<String> l = config.getIndexedProperties(name);
                    return row(spec, "OK", String.join(String.valueOf(LIST_SEP), l), "", "");
                }
                case "map": {
                    Map<String, String> m = new java.util.TreeMap<>(config.getValues(name, String.class, String.class));
                    List<String> l = new java.util.ArrayList<>();
                    for (Map.Entry<String, String> e : m.entrySet()) {
                        l.add(e.getKey() + "=" + e.getValue());
                    }
                    return row(spec, "OK", String.join(String.valueOf(LIST_SEP), l), "", "");
                }
                case "mapl": {
                    Map<String, List<String>> m = new java.util.TreeMap<>(
                            config.getValues(name, String.class, String.class, java.util.ArrayList::new));
                    List<String> l = new java.util.ArrayList<>();
                    for (Map.Entry<String, List<String>> e : m.entrySet()) {
                        l.add(e.getKey() + "=" + String.join(String.valueOf(ITEM_SEP), e.getValue()));
                    }
                    return row(spec, "OK", String.join(String.valueOf(LIST_SEP), l), "", "");
                }
                default:
                    return row(spec, "ERROR", "unknown-kind", "", "");
            }
        } catch (NoSuchElementException e) {
            String m = String.valueOf(e.getMessage());
            // Missing: SRCFG00014 (required property not found), SRCFG00040 (empty value that the
            // converter treats as null), SRCFG00041 (converted to null, e.g. the list ",") and SRCFG02004.
            // Any other NoSuchElement (secret keys, SRCFG00046...) is an error.
            if (m.contains("SRCFG00014") || m.contains("SRCFG00040") || m.contains("SRCFG00041")
                    || m.contains("SRCFG02004")) {
                return row(spec, "MISSING", "", "", "");
            }
            return row(spec, "ERROR", e.getClass().getSimpleName() + ": " + firstLine(m), "", "");
        } catch (Throwable t) {
            return row(spec, "ERROR", t.getClass().getSimpleName() + ": " + firstLine(String.valueOf(t.getMessage())), "", "");
        }
    }

    private static String value(String spec, io.smallrye.config.ConfigValue cv) {
        if (cv.hasProblems()) {
            // Unresolved expression, etc.: SmallRye leaves the value null and records the problem.
            return row(spec, "ERROR", "ConfigValue.problems: " + firstLine(cv.getProblems().get(0).getMessage()), "",
                    "");
        }
        if (cv.getValue() == null) {
            return row(spec, "MISSING", "", "", "");
        }
        return row(spec, "OK", cv.getValue(), String.valueOf(cv.getConfigSourceOrdinal()), cv.getConfigSourceName());
    }

    // ---- canonical dump of a mapping: Name{field=value,...} with fields in alphabetical order ----

    private static boolean isGroup(Type t) {
        return t instanceof Class<?> c && c.isInterface() && c.getName().startsWith("es.trading.oracle.Mappings$");
    }

    private static String dump(Object o, Class<?> iface) {
        java.lang.reflect.Method[] ms = iface.getDeclaredMethods();
        java.util.Arrays.sort(ms, java.util.Comparator.comparing(java.lang.reflect.Method::getName));
        List<String> fields = new ArrayList<>();
        for (java.lang.reflect.Method m : ms) {
            try {
                Object v = m.invoke(o);
                fields.add(m.getName() + "=" + format(v, m.getGenericReturnType()));
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
        }
        return iface.getSimpleName() + "{" + String.join(",", fields) + "}";
    }

    private static String format(Object v, Type t) {
        if (isGroup(t)) {
            return dump(v, (Class<?>) t);
        }
        if (t instanceof ParameterizedType p) {
            Class<?> raw = (Class<?>) p.getRawType();
            Type[] a = p.getActualTypeArguments();
            if (raw == Optional.class) {
                Optional<?> op = (Optional<?>) v;
                return op.isPresent() ? "Optional[" + format(op.get(), a[0]) + "]" : "Optional.empty";
            }
            if (raw == List.class || raw == java.util.Set.class) {
                List<String> l = new ArrayList<>();
                for (Object e : (java.util.Collection<?>) v) {
                    l.add(format(e, a[0]));
                }
                return "[" + String.join(",", l) + "]";
            }
            if (raw == Map.class) {
                Map<String, String> sorted = new java.util.TreeMap<>();
                for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet()) {
                    sorted.put(String.valueOf(e.getKey()), format(e.getValue(), a[1]));
                }
                List<String> l = new ArrayList<>();
                sorted.forEach((k, x) -> l.add(k + "=" + x));
                return "{" + String.join(",", l) + "}";
            }
        }
        return String.valueOf(v);
    }

    private static String firstLine(String s) {
        int i = s.indexOf('\n');
        return i < 0 ? s : s.substring(0, i);
    }

    private static String row(String spec, String status, String value, String ordinal, String source) {
        return spec + "\t" + status + "\t" + escape(value) + "\t" + ordinal + "\t" + escape(source) + "\n";
    }

    /** Same escaping as the Rust side: \\, \n, \r, \t and the other controls as \xNN. */
    static String escape(String s) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '\\':
                    sb.append("\\\\");
                    break;
                case '\n':
                    sb.append("\\n");
                    break;
                case '\r':
                    sb.append("\\r");
                    break;
                case '\t':
                    sb.append("\\t");
                    break;
                default:
                    if (c < 0x20) {
                        sb.append(String.format("\\x%02x", (int) c));
                    } else {
                        sb.append(c);
                    }
            }
        }
        return sb.toString();
    }

    // ------------------------------------------------------------ definition

    /** Contents of case.txt: {@code sys k=v}, {@code env K=V}, {@code default k=v}, {@code q kind name}. */
    static final class TestCase {
        final Map<String, String> sys = new LinkedHashMap<>();
        final Map<String, String> env = new LinkedHashMap<>();
        final Map<String, String> defaults = new LinkedHashMap<>();
        final List<String[]> mappings = new ArrayList<>();
        final List<String> queries = new ArrayList<>();

        static TestCase read(Path p) throws IOException {
            TestCase c = new TestCase();
            for (String line : Files.readAllLines(p, StandardCharsets.UTF_8)) {
                if (line.isBlank() || line.startsWith("#")) {
                    continue;
                }
                int sp = line.indexOf(' ');
                String cmd = line.substring(0, sp);
                String rest = line.substring(sp + 1);
                switch (cmd) {
                    case "sys":
                        put(c.sys, rest);
                        break;
                    case "env":
                        put(c.env, rest);
                        break;
                    case "default":
                        put(c.defaults, rest);
                        break;
                    case "mapping": {
                        int sp2 = rest.indexOf(' ');
                        c.mappings.add(new String[] { rest.substring(0, sp2), rest.substring(sp2 + 1) });
                        break;
                    }
                    case "q":
                        c.queries.add(rest);
                        break;
                    default:
                        throw new IOException("unknown directive in " + p + ": " + line);
                }
            }
            return c;
        }

        private static void put(Map<String, String> m, String kv) {
            int eq = kv.indexOf('=');
            m.put(kv.substring(0, eq), kv.substring(eq + 1));
        }
    }
}
