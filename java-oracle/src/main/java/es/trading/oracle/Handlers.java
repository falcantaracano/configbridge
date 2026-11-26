package es.trading.oracle;

import io.smallrye.config.SecretKeysHandler;

/**
 * Test secret handlers, discovered by {@code ServiceLoader} (as in Quarkus) through
 * {@code META-INF/services/io.smallrye.config.SecretKeysHandler}. Each one has its counterpart in
 * {@code tests/conformance.rs}.
 */
public final class Handlers {
    private Handlers() {
    }

    /** Reverses the text. */
    public static class Rev implements SecretKeysHandler {
        @Override
        public String decode(final String secret) {
            return new StringBuilder(secret).reverse().toString();
        }

        @Override
        public String getName() {
            return "rev";
        }
    }

    /** Converts to upper case. */
    public static class Up implements SecretKeysHandler {
        @Override
        public String decode(final String secret) {
            return secret.toUpperCase();
        }

        @Override
        public String getName() {
            return "up";
        }
    }

    /** Returns the text as is (to see whether the result is expanded again). */
    public static class Echo implements SecretKeysHandler {
        @Override
        public String decode(final String secret) {
            return secret;
        }

        @Override
        public String getName() {
            return "echo";
        }
    }

    /** Returns an empty string. */
    public static class Empty implements SecretKeysHandler {
        @Override
        public String decode(final String secret) {
            return "";
        }

        @Override
        public String getName() {
            return "empty";
        }
    }

    /** Always fails. */
    public static class Boom implements SecretKeysHandler {
        @Override
        public String decode(final String secret) {
            throw new IllegalStateException("boom");
        }

        @Override
        public String getName() {
            return "boom";
        }
    }
}
