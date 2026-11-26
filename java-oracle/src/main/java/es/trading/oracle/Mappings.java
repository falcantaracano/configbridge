package es.trading.oracle;

import java.util.List;
import java.util.Map;
import java.util.Optional;

import io.smallrye.config.ConfigMapping;
import io.smallrye.config.WithDefault;
import io.smallrye.config.WithName;
import io.smallrye.config.WithParentName;

/**
 * Fixed catalog of {@code @ConfigMapping} interfaces used to check the Rust derive. Each one has its
 * counterpart (same fields, in snake_case) in {@code tests/conformance.rs}.
 */
public final class Mappings {
    private Mappings() {
    }

    public interface Basic {
        String host();

        @WithDefault("8080")
        int port();

        Optional<String> apiKey();

        @WithName("max-retries")
        @WithDefault("3")
        int retries();

        List<String> tags();

        Optional<List<Integer>> nums();

        Map<String, String> labels();

        @WithDefault("a,b")
        List<String> dl();

        Optional<Double> ratio();

        Optional<Boolean> flag();
    }

    public interface Tls {
        boolean enabled();

        @WithDefault("TLSv1.3")
        String protocol();
    }

    public interface Proxy {
        String host();

        Optional<Integer> port();
    }

    public interface Endpoint {
        String url();

        @WithDefault("30")
        int timeout();
    }

    public interface Hook {
        String name();
    }

    public interface Common {
        @WithDefault("x")
        String label();
    }

    public interface Defaulted {
        String host();

        @WithDefault("3128")
        int port();
    }

    public interface Nested {
        Tls tls();

        Optional<Proxy> proxy();

        Map<String, Endpoint> endpoints();

        List<Hook> hooks();

        @WithParentName
        Common common();
    }

    /** An optional group with a field that has a default value. */
    public interface OptionalDefault {
        Optional<Defaulted> cd();
    }

    @ConfigMapping(namingStrategy = ConfigMapping.NamingStrategy.SNAKE_CASE)
    public interface Snake {
        int maxRetries();

        Map<String, List<Integer>> byName();

        Optional<String> twoWords();
    }

    @ConfigMapping(namingStrategy = ConfigMapping.NamingStrategy.VERBATIM)
    public interface Verb {
        int maxRetries();
    }
}
