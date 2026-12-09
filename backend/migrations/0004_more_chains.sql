-- More chains: Gigaboks, Matkroken, Jacobs and the online surplus-food shop Holdbart.
-- Groups left empty (can be set under Settings → Stores).
INSERT INTO chains (id, name, group_name, aliases)
SELECT gen_random_uuid(), v.name, NULL, v.aliases
FROM (VALUES
    ('Gigaboks', ARRAY['gigaboks']::TEXT[]),
    ('Matkroken', ARRAY['matkroken']::TEXT[]),
    ('Jacobs', ARRAY['jacobs', 'jacobs utvalgte']::TEXT[]),
    ('Holdbart', ARRAY['holdbart', 'holdbart.no']::TEXT[])
) AS v(name, aliases)
WHERE NOT EXISTS (SELECT 1 FROM chains c WHERE lower(c.name) = lower(v.name));
